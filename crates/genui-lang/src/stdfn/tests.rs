//! Replays 3,125 calls recorded from the original TypeScript functions
//! (`tests/fixtures/intelligent-ui`), each through a whole render.

use std::collections::BTreeMap;

use serde_json::{json, Value as Json};

use super::*;
use crate::{Library, Rendered, Stream};

fn repo(path: &str) -> String {
    let p = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn fixture(path: &str) -> String {
    repo(&format!("tests/fixtures/intelligent-ui/{path}"))
}

/// The Intelligent UI library, with `Probe(value)` to carry a result of any type.
fn library() -> Library {
    let mut spec: Json =
        serde_json::from_str(&repo("../../docs/libraries/intelligent-ui.json")).unwrap();
    spec["schema"]["$defs"]["Probe"] = json!({"type": "object", "properties": {"value": {}}});
    spec["schema"]["properties"]["Probe"] = json!({"$ref": "#/$defs/Probe"});
    Library::from_value(&spec).unwrap()
}

fn render(source: &str, lib: &Library, host: &StdHost) -> Rendered {
    let mut s = Stream::new();
    s.push(source);
    s.finish(lib, host)
}

/// The recording's `{"$num": "NaN"}` and `{"$utf16": [..]}`, as genui's JSON shows them.
fn plain(v: &Json) -> Json {
    match v {
        Json::Array(a) => a.iter().map(plain).collect(),
        Json::Object(m) => match (m.get("$num"), m.get("$utf16")) {
            (Some(n), _) if n == "-0" => json!(0.0),
            (Some(_), _) => Json::Null,
            (_, Some(u)) => {
                let u: Vec<u16> = serde_json::from_value(u.clone()).unwrap();
                json!(String::from_utf16_lossy(&u))
            }
            _ => m.iter().map(|(k, v)| (k.clone(), plain(v))).collect(),
        },
        v => v.clone(),
    }
}

/// Equal but for the order of keys (JavaScript moves keys such as "2026" to the front) and the
/// last digits of a number: `serde_json` reads the recording itself only to about one unit in
/// the last place, and `powf` is not V8's, nor the same on macOS and Linux.
fn equal(a: &Json, b: &Json, tolerance: f64) -> bool {
    match (a, b) {
        (Json::Number(a), Json::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
            a == b || (a - b).abs() <= a.abs() * tolerance
        }
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b, tolerance))
        }
        (Json::Object(a), Json::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, a)| b.get(k).is_some_and(|b| equal(a, b, tolerance)))
        }
        _ => a == b,
    }
}

/// Where genui differs from the recording on purpose: why, and text that marks the calls.
const DIFFERENT: &[(&str, &[&str])] = &[
    // The original leans on one engine's guesses: "5" is May 2001, "garbage 2026" January 2026.
    (
        "a date only some JavaScript engines read",
        &[
            "\"5\"",
            "\"5.2\"",
            "garbage",
            "2001.12.31",
            "05.02.2024",
            "12/01\"",
            "Feb 49 3",
            "Feb 50 3",
            " 0005-10 ",
            " 2026-01 ",
            "12:3.04",
            "\"2000 ",
            "\"2020\u{2028}",
            "trailing",
            "-000000-01-01",
        ],
    ),
    // `Date.UTC` reads year 99 as 1999. genui does so for a plain date, not for an instant.
    ("a year below 100", &["0099-01-03T", "-000001-12-01"]),
    (
        "the first or last day of a Date",
        &["8640000000000000", "-271821-04-19"],
    ),
    (
        "JavaScript prototypes",
        &["__proto__", "constructor", "\"join\"", "toString"],
    ),
    ("half of a surrogate pair", &["\\ud800", "\u{1f600}"]),
    // lang-core reads the malformed number `1e` as NaN, genui's lexer as 1.
    ("a malformed number", &[" 1e\n", "[1e,", " 1e,", "[1e]"]),
    // The newest locale data has a sign for SAR that most fonts cannot draw.
    ("the riyal sign", &["SAR"]),
    // Text and lists spread into objects of characters and items.
    (
        "a row that is not an object",
        &["a0 = [[\"a\", \"b\"]", "\"abc\""],
    ),
    ("more than MAX_ARRAY items", &["@Toggle", "$a0 = 4100\n"]),
    ("a range wider than a double", &["1e+308"]),
];

/// How many recorded calls fall in those groups.
const KNOWN: usize = 363;

#[test]
fn recorded_calls() {
    let data: Json = serde_json::from_str(&fixture("functions.json")).unwrap();
    let zones: Json = serde_json::from_str(&fixture("zones.json")).unwrap();
    let lib = library();
    let mut known_count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut failed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in data["cases"].as_array().unwrap() {
        let name = c["function"].as_str().unwrap();
        let zone = c["zone"].as_str().unwrap_or("UTC");
        let env = json!({"nowMs": data["header"]["clock"], "offsets": zones[zone], "seed": 1});
        let host = StdHost::new(Env::from_json(&env).unwrap());
        if let Some(d) = c["draws"].as_array() {
            *host.draws.borrow_mut() = d.iter().filter_map(Json::as_f64).collect();
        }
        let r = render(c["source"].as_str().unwrap(), &lib, &host);
        let mut got = r.root["props"]["value"].clone();
        let want = plain(&c["value"]);
        // JavaScript loses a column of this name; genui keeps it.
        if let (true, Json::Array(rows)) = (name == "Pivot", &mut got) {
            rows.iter_mut()
                .filter_map(Json::as_object_mut)
                .for_each(|r| drop(r.shift_remove("__proto__")));
        }
        let failing =
            c["errors"].as_array().is_some_and(|e| !e.is_empty()) || c.get("parseErrors").is_some();
        // `@Payment` subtracts a power from 1, so at a low rate one unit in the
        // last place of `powf` grows to 1.2e-13 of the answer.
        let tolerance = if name == "Payment" { 1e-12 } else { 1e-13 };
        if !equal(&got, &want, tolerance) || failing == r.errors.is_empty() {
            let source = c["source"].as_str().unwrap();
            // The original lets a boolean or a list through as a date or as text.
            let typed = r
                .errors
                .iter()
                .any(|e| e.message.ends_with("has the wrong type"));
            let known = DIFFERENT
                .iter()
                .find(|(_, marks)| marks.iter().any(|m| source.contains(m)));
            let why = match known {
                _ if typed => Some("an argument of the wrong type"),
                // genui drops an item of the wrong type from a list without an error.
                _ if c["rule"] == "pruned array items" || source.contains("\"bad\", 1]") => {
                    Some("a list item of the wrong type")
                }
                k => k.map(|(why, _)| *why),
            };
            if let Some(why) = why {
                *known_count.entry(why).or_default() += 1;
                continue;
            }
            failed.entry(name.into()).or_default().push(format!(
                "{} {zone}\n    want {want} {}\n    got  {got} {:?}",
                c["source"],
                c["errors"],
                r.errors.iter().map(|e| &e.message).collect::<Vec<_>>()
            ));
        }
    }
    println!("{known_count:#?}");
    for (k, v) in &failed {
        println!("{k}: {}", v.len());
        v.iter().for_each(|s| println!("  {s}"));
    }
    assert!(failed.is_empty());
    // A new difference inside a known group must not pass unseen.
    assert_eq!(known_count.values().sum::<usize>(), KNOWN);
}

/// The published examples. Three use values their own library excludes.
#[test]
fn published_examples() {
    let spec: Json =
        serde_json::from_str(&repo("../../docs/libraries/intelligent-ui.json")).unwrap();
    let lib = Library::from_value(&spec).unwrap();
    let env = json!({"nowMs": 1791581400000u64, "offsets": [[0, 0]], "seed": 1});
    let host = StdHost::new(Env::from_json(&env).unwrap());
    let dir = format!(
        "{}/tests/fixtures/intelligent-ui/examples",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 66);
    let mut rejected = Vec::new();
    for n in names {
        let r = render(&fixture(&format!("examples/{n}")), &lib, &host);
        assert!(r.diagnostics.is_empty(), "{n}: {:?}", r.diagnostics);
        if !r.errors.is_empty() {
            assert!(r.errors.iter().all(|e| e.code == "type-mismatch"), "{n}");
            rejected.push(n);
        }
    }
    assert_eq!(rejected, ["Chart-8.oui", "Chart-9.oui", "Popover-1.oui"]);
}

fn value(source: &str, host: &StdHost) -> (Json, Vec<String>) {
    let r = render(&format!("root = Probe({source})"), &library(), host);
    let errors = r.errors.iter().map(|e| e.message.clone()).collect();
    (r.root["props"]["value"].clone(), errors)
}

#[test]
fn what_the_app_did_not_set_is_an_error() {
    let bare = StdHost::default();
    for (call, missing) in [
        ("@Now()", "current time"),
        ("@Today()", "current time"),
        ("@FormatDate(1791581400000)", "time zone"),
        ("@Bucket([1791581400000], \"\", \"day\")", "time zone"),
        ("@Random(1, 6)", "random seed"),
        ("@Shuffle([1, 2])", "random seed"),
    ] {
        let (v, errors) = value(call, &bare);
        assert!(v.is_null(), "{call}");
        assert!(errors[0].contains(missing), "{call}: {errors:?}");
    }
    // A plain date needs no zone.
    assert_eq!(
        value("@FormatDate(\"2026-10-09\", \"long\")", &bare),
        (json!("Friday, October 9, 2026"), vec![])
    );
}

#[test]
fn a_bad_environment_is_refused() {
    for bad in [
        "[]",
        r#"{"now": 1}"#,
        r#"{"nowMs": "x"}"#,
        r#"{"nowMs": 1e300}"#,
        r#"{"offsets": [[0]]}"#,
        r#"{"offsets": [[5, 0], [5, 60]]}"#,
        r#"{"offsets": [[0, 5000]]}"#,
        r#"{"seed": "x"}"#,
    ] {
        let j: Json = serde_json::from_str(bad).unwrap();
        assert!(Env::from_json(&j).is_err(), "{bad}");
    }
    assert_eq!(Env::from_json(&json!({})), Ok(Env::default()));
}

#[test]
fn random_values_change_on_a_click_and_not_between() {
    let lib = Library::from_value(&json!({"schema": {
        "properties": {"Page": {"$ref": "#/$defs/Page"}},
        "$defs": {"Page": {"type": "object", "properties": {"a": {}, "b": {}, "go": {}}}},
        "functions": {"Random": {"params": {"type": "object",
            "properties": {"min": {"type": "number"}, "max": {"type": "number"}},
            "required": ["min", "max"]}, "returns": {"type": "number"}}}
    }}))
    .unwrap();
    let host = StdHost::new(Env {
        seed: Some(7),
        ..Default::default()
    });
    let mut s = Stream::new();
    s.push("$n = 0\nroot = Page(@Random(0, 1), $n, Action([@Set($n, @Random(0, 1))]))");
    let first = s.finish(&lib, &host).root;
    assert_eq!(s.finish(&lib, &host).root, first);
    let mut rolls = vec![first["props"]["a"].clone()];
    for _ in 0..3 {
        s.dispatch(&lib, &host, Some("/props/go"), None, "")
            .unwrap();
        rolls.push(s.finish(&lib, &host).root["props"]["b"].clone());
    }
    for i in 0..rolls.len() {
        assert!(!rolls[..i].contains(&rolls[i]), "{rolls:?}");
    }
}

/// Each of these once could have asked for far more work or memory than its text is worth.
#[test]
fn costly_calls_stop_at_a_limit() {
    let host = StdHost::new(Env::default());
    let start = std::time::Instant::now();
    for call in [
        "@MovingAvg(@Range(0, 10000), \"\", 10000)".to_string(),
        "@Range(0, 1e300)".to_string(),
        "@Chunk([@Range(0, 10000)], 1e300)".to_string(),
        "@Bucket([0, 8000000000000000], \"\", \"day\")".to_string(),
        "@Pivot(@Each(@Range(0, 2000), \"i\", {a: i, b: i}), \"a\", \"b\")".to_string(),
        format!(
            "@Replace(\"{}\", \"a\", \"{}\")",
            "a".repeat(40_000),
            "b".repeat(40_000)
        ),
        format!(
            "@Update(@Each(@Range(0, 9000), \"i\", {{a: 1}}), \"a\", 1, \"b\", \"{}\")",
            "b".repeat(100_000)
        ),
        "@AddDays(\"2026-01-01\", 1e300)".to_string(),
        "@AddMonths(\"2026-01-01\", 999999999)".to_string(),
    ] {
        let mut env = host.env.clone();
        env.offsets = vec![(0.0, 0.0)];
        let (v, errors) = value(&call, &StdHost::new(env));
        let shown = &call[..call.len().min(60)];
        if shown.starts_with("@Chunk") {
            assert!(errors.is_empty(), "{shown}: {errors:?}");
        } else {
            assert!(v.is_null() && !errors.is_empty(), "{shown}: {errors:?}");
        }
    }
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
