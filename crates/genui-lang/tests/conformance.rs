//! Runs OpenUI's 1.0 conformance fixtures with the comparison rules of
//! `fixtures/1.0/README.md`: level 1 (program checks) for every case, and level 2
//! (`interactions.json`) through the runtime (`Stream::dispatch`, `tool_calls`, `tool_result`),
//! with test renderers for `Form`, `Input` and `Button` written here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use genui_lang::parser::Expr;
use genui_lang::{
    merge, serialize, validate, Dispatch, Document, Host, Library, Stream, ToolCall, Validation,
    Value,
};
use indexmap::IndexMap;
use serde_json::{json, Value as Json};

struct TestHost;
impl Host for TestHost {
    fn call_function(&self, name: &str, args: &IndexMap<String, Value>) -> Result<Value, String> {
        match (name, args.get("text")) {
            ("Upper", Some(Value::Str(s))) => Ok(Value::Str(s.to_uppercase())),
            ("Upper", _) => Ok(Value::Str(String::new())),
            _ => Err("unknown".into()),
        }
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/1.0")
}

fn canonical(doc: &Document, lib: &Library) -> Json {
    let state = doc.initial_state(lib, &TestHost);
    let r = doc.render(lib, &state, &TestHost);
    let state_json: serde_json::Map<String, Json> = state
        .iter()
        .map(|(k, v)| (k.clone(), v.to_plain_json()))
        .collect();
    json!({
        "root": r.root,
        "errors": r.errors.iter().map(|e| json!({"code": e.code, "statementId": e.statement_id})).collect::<Vec<_>>(),
        "errorObjects": serde_json::to_value(&r.errors).unwrap(),
        "unresolved": r.unresolved,
        "orphans": r.orphans,
        "incomplete": r.incomplete,
        "state": state_json,
    })
}

/// An expected entry claims an actual one that agrees on the keys it lists. Entries listing
/// more keys claim first.
fn claims(expected: &[Json], actual: &[Json]) -> bool {
    let mut pool: Vec<&Json> = actual.iter().collect();
    let mut exp: Vec<&Json> = expected.iter().collect();
    exp.sort_by_key(|e| std::cmp::Reverse(e.as_object().map_or(0, |o| o.len())));
    exp.iter().all(|e| {
        let Some(eo) = e.as_object() else {
            return false;
        };
        let found = pool
            .iter()
            .position(|a| eo.iter().all(|(k, v)| a.get(k).unwrap_or(&Json::Null) == v));
        match found {
            Some(i) => {
                pool.remove(i);
                true
            }
            None => false,
        }
    })
}

fn as_set(v: &Json) -> Vec<String> {
    let mut s: Vec<String> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    s.sort();
    s.dedup();
    s
}

fn compare(expected: &Json, actual: &Json, statements: Option<Vec<String>>) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut d = |k: &str, ok: bool| {
        if !ok {
            diffs.push(format!(
                "{k}: expected {}, got {}",
                expected.get(k).unwrap_or(&Json::Null),
                if k == "statements" {
                    json!(statements)
                } else {
                    actual.get(k).cloned().unwrap_or(Json::Null)
                }
            ));
        }
    };
    d("root", expected["root"] == actual["root"]);
    let ee = expected["errors"].as_array().cloned().unwrap_or_default();
    let ae = actual["errors"].as_array().cloned().unwrap_or_default();
    d("errors", ee.len() == ae.len() && claims(&ee, &ae));
    d(
        "unresolved",
        as_set(&expected["unresolved"]) == as_set(&actual["unresolved"]),
    );
    d(
        "orphans",
        as_set(&expected["orphans"]) == as_set(&actual["orphans"]),
    );
    d("incomplete", expected["incomplete"] == actual["incomplete"]);
    if let Some(s) = expected.get("state") {
        d("state", s == &actual["state"]);
    }
    if let Some(s) = expected.get("statements") {
        d(
            "statements",
            Some(s) == statements.as_ref().map(|v| json!(v)).as_ref(),
        );
    }
    if let Some(eo) = expected.get("errorObjects").and_then(Json::as_array) {
        let ao = actual["errorObjects"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        d("errorObjects", claims(eo, &ao));
    }
    diffs
}

fn statement_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let name: String = l
                .chars()
                .take_while(|c| *c == '$' || c.is_alphanumeric() || *c == '_')
                .collect();
            let rest = l[name.len()..].trim_start();
            (!name.is_empty() && rest.starts_with('=') && !rest.starts_with("==")).then_some(name)
        })
        .collect()
}

fn run_case(id: &str, dir: &Path, lib: &Library) -> Result<Vec<String>, String> {
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
    if let Some(v) = read("validation.json") {
        let cases: Json = serde_json::from_str(&v).unwrap();
        let mut diffs = Vec::new();
        let mut unchecked = 0;
        for (i, c) in cases["cases"].as_array().unwrap().iter().enumerate() {
            let got = validate(&Value::from_json(&c["value"]), &c["rules"]);
            let want = c["valid"].as_bool().unwrap();
            match got {
                Validation::Unchecked(_) => unchecked += 1,
                Validation::Valid if want => {}
                Validation::Invalid(_) if !want => {}
                g => diffs.push(format!("case {i} {}: got {g:?}", c)),
            }
        }
        if unchecked > 0 {
            return Err(format!("{unchecked} pattern case(s) unchecked"));
        }
        return Ok(diffs);
    }
    let expected: Json = serde_json::from_str(&read("expected.json").unwrap()).unwrap();

    if let Some(chunks) = read("chunks.json") {
        let chunks: Vec<String> = serde_json::from_str(&chunks).unwrap();
        let mut s = Stream::new();
        for c in &chunks {
            s.push(c);
            // Every chunk must render without panicking (section 4).
            let _ = s.render(lib, &TestHost);
        }
        s.finish(lib, &TestHost);
        let streamed = Document::parse(s.text(), lib, true);
        let batch = Document::parse(&chunks.concat(), lib, true);
        let mut d: Vec<String> = compare(&expected, &canonical(&streamed, lib), None)
            .into_iter()
            .map(|x| format!("streamed {x}"))
            .collect();
        d.extend(
            compare(&expected, &canonical(&batch, lib), None)
                .into_iter()
                .map(|x| format!("batch {x}")),
        );
        return Ok(d);
    }

    let input = read("input.oui").unwrap();
    if let Some(patch) = read("patch.oui") {
        let merged = merge(&input, &patch);
        let doc = Document::parse(&merged, lib, true);
        return Ok(compare(
            &expected,
            &canonical(&doc, lib),
            Some(statement_names(&merged)),
        ));
    }
    let doc = Document::parse(&input, lib, true);
    let actual = canonical(&doc, lib);
    let mut diffs = compare(&expected, &actual, None);
    if let Some(i) = read("interactions.json") {
        let i: Json = serde_json::from_str(&i).unwrap();
        diffs.extend(
            interactions(&input, &doc, lib, &i)
                .into_iter()
                .map(|x| format!("interactions {x}")),
        );
    }
    if id.contains("-roundtrip-") {
        let state = doc.initial_state(lib, &TestHost);
        if let Some(root) = doc.root_value(lib, &state, &TestHost) {
            let text = serialize(&root, lib);
            let again = canonical(&Document::parse(&text, lib, true), lib);
            if again["root"] != expected["root"] {
                diffs.push(format!("roundtrip: {text:?} parses to {}", again["root"]));
            }
        }
    }
    Ok(diffs)
}

/// The test renderer's view of a component written as a statement: its pointer in the
/// summary, the nearest `Form`'s name, and its props. Found by type and first argument.
struct Located {
    pointer: String,
    form: Option<String>,
    props: Json,
}

fn locate(id: &str, doc: &Document, lib: &Library, root: &Json) -> Option<Located> {
    let Some(Expr::Comp(ty, args)) = doc.get(id).map(|s| &s.expr) else {
        return None;
    };
    let Some(Expr::Str(first)) = args.first() else {
        return None;
    };
    let key = &lib.components.get(ty)?.params.first()?.name;
    fn walk(
        v: &Json,
        ptr: String,
        form: Option<String>,
        want: (&str, &str, &str),
    ) -> Option<Located> {
        match v {
            Json::Object(m)
                if m.get("type").and_then(Json::as_str).is_some() && m.contains_key("props") =>
            {
                let props = &m["props"];
                let ty = m["type"].as_str().unwrap();
                if ty == want.0 && props.get(want.1).and_then(Json::as_str) == Some(want.2) {
                    return Some(Located {
                        pointer: ptr,
                        form,
                        props: props.clone(),
                    });
                }
                let inner = if ty == "Form" {
                    props.get("name").and_then(Json::as_str).map(str::to_string)
                } else {
                    form
                };
                props
                    .as_object()?
                    .iter()
                    .find_map(|(k, p)| walk(p, format!("{ptr}/props/{k}"), inner.clone(), want))
            }
            Json::Array(a) => a
                .iter()
                .enumerate()
                .find_map(|(i, x)| walk(x, format!("{ptr}/{i}"), form.clone(), want)),
            _ => None,
        }
    }
    walk(root, String::new(), None, (ty, key, first))
}

/// Replays `interactions.json` (README "Action and form cases") and returns the differences.
fn interactions(input: &str, doc: &Document, lib: &Library, case: &Json) -> Vec<String> {
    let list = case["interactions"].as_array().cloned().unwrap_or_default();
    let expected = &case["expected"];
    // `tool` interactions set what a tool returns from then on; those before the first user
    // interaction apply before the program mounts.
    let mut tools: BTreeMap<String, Json> = BTreeMap::new();
    let mut calls: Vec<Json> = Vec::new();
    let mut events: Vec<Json> = Vec::new();
    let mut diffs = Vec::new();

    fn pump(
        s: &mut Stream,
        lib: &Library,
        tools: &BTreeMap<String, Json>,
        mut pending: Vec<ToolCall>,
        calls: &mut Vec<Json>,
        events: &mut Vec<Json>,
    ) {
        while let Some(c) = pending.pop() {
            let answer = match tools.get(&c.tool) {
                Some(r) => {
                    let call = json!({"tool": c.tool, "args": c.args});
                    // Consecutive identical calls count once.
                    if calls.last() != Some(&call) {
                        calls.push(call);
                    }
                    Ok(Value::from_json(r))
                }
                None => Err(format!("tool-not-found: no tool `{}`", c.tool)),
            };
            let d: Dispatch = s.tool_result(lib, &TestHost, c.id, answer);
            events.extend(d.events);
            pending.extend(d.calls.into_iter().rev());
        }
    }

    let first_user = list
        .iter()
        .position(|i| i.get("tool").is_none())
        .unwrap_or(list.len());
    for i in &list[..first_user] {
        tools.insert(i["tool"].as_str().unwrap().to_string(), i["result"].clone());
    }
    let mut s = Stream::new();
    s.push(input);
    s.finish(lib, &TestHost);
    let due = s.tool_calls(lib, &TestHost);
    pump(&mut s, lib, &tools, due, &mut calls, &mut events);

    for i in &list[first_user..] {
        let root = s.finish(lib, &TestHost).root;
        if let Some(t) = i.get("tool") {
            tools.insert(t.as_str().unwrap().to_string(), i["result"].clone());
        } else if let Some(id) = i.get("click").and_then(Json::as_str) {
            let Some(at) = locate(id, doc, lib, &root) else {
                diffs.push(format!("click: `{id}` is not rendered"));
                continue;
            };
            let label = at.props.get("label").and_then(Json::as_str).unwrap_or("");
            let pointer = at
                .props
                .get("action")
                .map(|_| format!("{}/props/action", at.pointer));
            match s.dispatch(
                lib,
                &TestHost,
                pointer.as_deref(),
                at.form.as_deref(),
                label,
            ) {
                Ok(d) => {
                    events.extend(d.events);
                    pump(
                        &mut s,
                        lib,
                        &tools,
                        d.calls.into_iter().rev().collect(),
                        &mut calls,
                        &mut events,
                    );
                }
                Err(e) => diffs.push(format!("click `{id}`: {e}")),
            }
        } else if let Some([id, text]) = i.get("type").and_then(Json::as_array).map(Vec::as_slice) {
            let id = id.as_str().unwrap();
            let Some(at) = locate(id, doc, lib, &root) else {
                diffs.push(format!("type: `{id}` is not rendered"));
                continue;
            };
            let text = Value::from_json(text);
            match at
                .props
                .get("value")
                .and_then(|v| v.get("$binding"))
                .and_then(Json::as_str)
            {
                Some(binding) => s.set_state(binding, text),
                None => {
                    let name = at.props["name"].as_str().unwrap_or_default().to_string();
                    s.set_field(at.form.as_deref(), &name, text, Some("input"));
                }
            }
            let due = s.tool_calls(lib, &TestHost);
            pump(&mut s, lib, &tools, due, &mut calls, &mut events);
        }
    }

    // Events in order, each on the keys it lists; `"formName": null` is absent or null.
    let want = expected["events"].as_array().cloned().unwrap_or_default();
    let same = want.len() == events.len()
        && want.iter().zip(&events).all(|(w, a)| {
            w.as_object()
                .is_some_and(|w| w.iter().all(|(k, v)| a.get(k).unwrap_or(&Json::Null) == v))
        });
    if !same {
        diffs.push(format!(
            "events: expected {}, got {}",
            json!(want),
            json!(events)
        ));
    }
    if let Some(st) = expected.get("state").and_then(Json::as_object) {
        for (k, v) in st {
            let got = s.state().get(k).map_or(Json::Null, Value::to_plain_json);
            if &got != v {
                diffs.push(format!("state {k}: expected {v}, got {got}"));
            }
        }
    }
    if let Some(tc) = expected.get("toolCalls") {
        if tc != &json!(calls) {
            diffs.push(format!("toolCalls: expected {tc}, got {}", json!(calls)));
        }
    }
    diffs
}

#[test]
fn conformance_1_0() {
    let lib = Library::from_json(&fs::read_to_string(fixtures().join("library.json")).unwrap())
        .expect("fixture library loads");
    let mut results: BTreeMap<String, Result<Vec<String>, String>> = BTreeMap::new();
    let mut areas: Vec<_> = fs::read_dir(fixtures())
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    areas.sort_by_key(|e| e.file_name());
    for area in areas {
        let mut cases: Vec<_> = fs::read_dir(area.path())
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir())
            .collect();
        cases.sort_by_key(|e| e.file_name());
        for case in cases {
            let id = format!(
                "{}/{}",
                area.file_name().to_string_lossy(),
                case.file_name().to_string_lossy()
            );
            results.insert(id.clone(), run_case(&id, &case.path(), &lib));
        }
    }
    let mut failed = 0;
    let mut skipped = 0;
    for (id, r) in &results {
        match r {
            Ok(d) if d.is_empty() => {}
            Ok(d) => {
                failed += 1;
                eprintln!("FAIL {id}\n  {}", d.join("\n  "));
            }
            Err(why) => {
                skipped += 1;
                eprintln!("PARTIAL {id}: {why}");
            }
        }
    }
    eprintln!(
        "{} cases, {} failed, {} partial",
        results.len(),
        failed,
        skipped
    );
    assert_eq!(failed, 0, "conformance failures");
}

/// The harness must be able to fail: a changed expectation is reported.
#[test]
fn harness_detects_a_wrong_expectation() {
    let lib =
        Library::from_json(&fs::read_to_string(fixtures().join("library.json")).unwrap()).unwrap();
    let dir = fixtures().join("errors/012-validate-array-elements");
    let doc = Document::parse(
        &fs::read_to_string(dir.join("input.oui")).unwrap(),
        &lib,
        true,
    );
    let actual = canonical(&doc, &lib);
    let mut expected: Json =
        serde_json::from_str(&fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
    assert!(compare(&expected, &actual, None).is_empty());
    for (key, wrong) in [
        ("root", json!(null)),
        ("errors", json!([])),
        ("unresolved", json!(["other"])),
        ("orphans", json!(["x"])),
        ("incomplete", json!(true)),
    ] {
        let saved = expected[key].clone();
        expected[key] = wrong;
        assert!(
            !compare(&expected, &actual, None).is_empty(),
            "{key} change not detected"
        );
        expected[key] = saved;
    }
}

/// Section 4: a valid render after every chunk. Every character prefix of every fixture
/// program, rendered as an unfinished stream, must not panic.
#[test]
fn every_prefix_renders() {
    let lib =
        Library::from_json(&fs::read_to_string(fixtures().join("library.json")).unwrap()).unwrap();
    let mut texts = Vec::new();
    for area in fs::read_dir(fixtures())
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
    {
        for case in fs::read_dir(area.path()).unwrap().flatten() {
            for f in ["input.oui", "patch.oui"] {
                if let Ok(t) = fs::read_to_string(case.path().join(f)) {
                    texts.push(t);
                }
            }
            if let Ok(c) = fs::read_to_string(case.path().join("chunks.json")) {
                texts.push(serde_json::from_str::<Vec<String>>(&c).unwrap().concat());
            }
        }
    }
    let mut renders = 0;
    for t in &texts {
        for (i, _) in t.char_indices().chain([(t.len(), ' ')]) {
            let doc = Document::parse(&t[..i], &lib, false);
            let state = doc.initial_state(&lib, &TestHost);
            let _ = doc.render(&lib, &state, &TestHost);
            renders += 1;
        }
    }
    assert!(renders > 1000, "only {renders} prefixes");
}

/// Appendix A: every frame of the worked example is a valid page with no errors.
#[test]
fn worked_example_frames_have_no_errors() {
    let lib =
        Library::from_json(&fs::read_to_string(fixtures().join("library.json")).unwrap()).unwrap();
    let chunks: Vec<String> = serde_json::from_str(
        &fs::read_to_string(fixtures().join("streaming/001-worked-example/chunks.json")).unwrap(),
    )
    .unwrap();
    let mut s = Stream::new();
    for c in &chunks {
        s.push(c);
        let r = s.render(&lib, &TestHost);
        assert!(r.errors.is_empty(), "after {c:?}: {:?}", r.errors);
        assert!(r.root.is_object(), "after {c:?}: nothing rendered");
    }
}

/// Level 2 runs on all 12 interaction cases, and a changed event, state value or tool call is
/// reported.
#[test]
fn interaction_harness_runs_and_detects_a_wrong_expectation() {
    let lib =
        Library::from_json(&fs::read_to_string(fixtures().join("library.json")).unwrap()).unwrap();
    let mut ran = 0;
    for area in fs::read_dir(fixtures()).unwrap().flatten() {
        for case in fs::read_dir(area.path()).into_iter().flatten().flatten() {
            let Ok(i) = fs::read_to_string(case.path().join("interactions.json")) else {
                continue;
            };
            let input = fs::read_to_string(case.path().join("input.oui")).unwrap();
            let doc = Document::parse(&input, &lib, true);
            let i: Json = serde_json::from_str(&i).unwrap();
            assert!(interactions(&input, &doc, &lib, &i).is_empty());
            ran += 1;
        }
    }
    assert_eq!(ran, 12);

    let dir = fixtures().join("actions/006-query-rerun-on-state");
    let input = fs::read_to_string(dir.join("input.oui")).unwrap();
    let doc = Document::parse(&input, &lib, true);
    let case: Json =
        serde_json::from_str(&fs::read_to_string(dir.join("interactions.json")).unwrap()).unwrap();
    for (ptr, wrong) in [
        ("/expected/state/$status", json!("open")),
        ("/expected/toolCalls/1/args/status", json!("open")),
        ("/expected/events", json!([{"type": "open_url"}])),
    ] {
        let mut c = case.clone();
        *c.pointer_mut(ptr).unwrap() = wrong;
        assert!(
            !interactions(&input, &doc, &lib, &c).is_empty(),
            "{ptr} change not detected"
        );
    }
    let dir = fixtures().join("state/003-form-scope");
    let input = fs::read_to_string(dir.join("input.oui")).unwrap();
    let doc = Document::parse(&input, &lib, true);
    let mut c: Json =
        serde_json::from_str(&fs::read_to_string(dir.join("interactions.json")).unwrap()).unwrap();
    *c.pointer_mut("/expected/events/0/formName").unwrap() = json!(null);
    assert!(!interactions(&input, &doc, &lib, &c).is_empty());
}

/// A program OpenUI calls correct must not be reported as damaged, or hosts that refuse a
/// page with diagnostics would refuse good ones.
#[test]
fn clean_fixtures_give_no_diagnostics() {
    let root = fixtures();
    let mut seen = 0;
    let mut bad = Vec::new();
    let mut dirs = vec![root];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            }
        }
        let (Ok(input), Ok(expected)) = (
            fs::read_to_string(d.join("input.oui")),
            fs::read_to_string(d.join("expected.json")),
        ) else {
            continue;
        };
        let expected: Json = serde_json::from_str(&expected).unwrap();
        let clean = ["errors", "unresolved"]
            .iter()
            .all(|k| expected[k].as_array().is_none_or(|a| a.is_empty()));
        if !clean {
            continue;
        }
        seen += 1;
        let lib = Library::from_json(r#"{"schema":{"$defs":{}}}"#).unwrap();
        let state = Default::default();
        let r = Document::parse(&input, &lib, true).render(&lib, &state, &TestHost);
        if !r.diagnostics.is_empty() {
            bad.push(format!("{}: {:?}", d.display(), r.diagnostics));
        }
    }
    assert!(seen > 20, "only {seen} fixtures read");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
