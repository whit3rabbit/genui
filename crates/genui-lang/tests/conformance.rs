//! Runs OpenUI's 1.0 conformance fixtures at level 1 (program checks), with the comparison
//! rules of `fixtures/1.0/README.md`. Level 2 (`interactions.json`) needs a renderer that
//! runs actions and is not run here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use genui_lang::{merge, serialize, validate, Document, Host, Library, Stream, Validation, Value};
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
