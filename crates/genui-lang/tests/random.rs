//! Random input, no fuzzing dependency: fixture programs with random edits, and soup made of
//! the language's own tokens. A model's output is untrusted, so none of it may panic, hang,
//! or produce unbounded output. Seeded, so a failure names the case that reproduces it.
//!
//! `GENUI_RANDOM_CASES=200000 cargo test --release --test random` runs a longer pass.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use genui_lang::diagnostics::MAX_DIAGNOSTICS;
use genui_lang::{
    merge, prepare, render, repair_prompt, serialize, Document, Env, Library, NoHost, StdHost,
    Stream, ToolCall, Value,
};

/// xorshift64*: deterministic and dependency-free.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

const TOKENS: &[&str] = &[
    "root",
    " = ",
    "\n",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ":",
    ".",
    "?",
    " : ",
    "+",
    "-",
    "*",
    "/",
    "%",
    "==",
    "!=",
    "<=",
    ">",
    "&&",
    "||",
    "!",
    "\"",
    "'",
    "\\",
    "\"x\"",
    "'y'",
    "1",
    "-2.5e3",
    "0x10",
    "true",
    "null",
    "$v",
    "$v = ",
    "@Each(",
    "@Count(",
    "@Set($v, ",
    "@ToAssistant(",
    "@Sort(",
    "Action([",
    "Query(\"t\", {}, ",
    "Mutation(\"m\", {})",
    "Stack(",
    "Card(",
    "Text(",
    "Button(",
    "Input(",
    "a",
    "b",
    "item",
    "// c\n",
    "# c\n",
    "```openui\n",
    "```\n",
    "]]>openui:",
    "é",
    "\u{1F600}",
    "\u{2028}",
    " ",
];

fn library() -> Library {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/1.0/library.json");
    Library::from_json(&fs::read_to_string(path).unwrap()).unwrap()
}

fn seeds() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/1.0");
    let mut out = Vec::new();
    for area in fs::read_dir(&root)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
    {
        for case in fs::read_dir(area.path()).unwrap().flatten() {
            if let Ok(t) = fs::read_to_string(case.path().join("input.oui")) {
                out.push(t);
            }
        }
    }
    out.sort();
    out
}

fn soup(rng: &mut Rng) -> String {
    (0..rng.below(60)).map(|_| *rng.pick(TOKENS)).collect()
}

/// Insert, delete or duplicate a slice of a fixture program, on character boundaries.
fn mutate(rng: &mut Rng, base: &str) -> String {
    let mut s: Vec<char> = base.chars().collect();
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(s.len() + 1);
        match rng.below(3) {
            0 => {
                let ins: Vec<char> = rng.pick(TOKENS).chars().collect();
                s.splice(at..at, ins);
            }
            1 => {
                let end = (at + rng.below(12)).min(s.len());
                s.drain(at..end);
            }
            _ => {
                let end = (at + rng.below(40)).min(s.len());
                let dup: Vec<char> = s[at..end].to_vec();
                s.splice(at..at, dup);
            }
        }
    }
    s.into_iter().collect()
}

fn check(lib: &Library, text: &str, case: usize) {
    let started = Instant::now();
    let _ = prepare(text);
    for final_ in [false, true] {
        let doc = Document::parse(text, lib, final_);
        let state = doc.initial_state(lib, &NoHost);
        let r = doc.render(lib, &state, &NoHost);
        // Output is bounded by the evaluation budget, whatever the program.
        assert!(
            r.root.to_string().len() < 64 << 20,
            "case {case}: huge output"
        );
        if final_ {
            if let Some(root) = doc.root_value(lib, &state, &NoHost) {
                let _ = Document::parse(&serialize(&root, lib), lib, true);
            }
        }
    }
    // Streamed in three chunks, split on character boundaries.
    let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut s = Stream::new();
    let (a, b) = match cuts.len() {
        0 => (0, 0),
        n => (cuts[n / 3], cuts[2 * n / 3]),
    };
    for chunk in [&text[..a], &text[a..b], &text[b..]] {
        s.push(chunk);
        let _ = s.render(lib, &NoHost);
    }
    let done = s.finish(lib, &NoHost);
    runtime(lib, &mut s, &done.root);
    let _ = merge(text, "root = Card(\"x\")\nb = null");
    let batch = render(text, lib, true, &NoHost).0;
    assert_eq!(done.diagnostics, batch.diagnostics, "streamed differs");
    assert!(batch.diagnostics.len() <= MAX_DIAGNOSTICS);
    let _ = repair_prompt(text, lib, &NoHost);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "case {case} took {:?}: {text:?}",
        started.elapsed()
    );
}

/// Drives the runtime: answers every tool call (its own arguments as the result, or an
/// error), clicks every action in the tree, and answers what that starts. Uses no randomness,
/// so the generated inputs stay the same.
fn runtime(lib: &Library, s: &mut Stream, root: &serde_json::Value) {
    fn actions(v: &serde_json::Value, ptr: String, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                if m.get("actions").is_some_and(serde_json::Value::is_array) {
                    out.push(ptr.clone());
                }
                for (k, x) in m {
                    let k = k.replace('~', "~0").replace('/', "~1");
                    actions(x, format!("{ptr}/{k}"), out);
                }
            }
            serde_json::Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    actions(x, format!("{ptr}/{i}"), out);
                }
            }
            _ => {}
        }
    }
    let mut pending: Vec<ToolCall> = s.tool_calls(lib, &NoHost);
    let mut answered = 0;
    let mut answer = |s: &mut Stream, pending: &mut Vec<ToolCall>| {
        while let Some(c) = pending.pop() {
            answered += 1;
            if answered > 64 {
                return;
            }
            let r = if c.id % 3 == 0 {
                Err("tool-error: no".to_string())
            } else {
                Ok(Value::from_json(&c.args))
            };
            pending.extend(s.tool_result(lib, &NoHost, c.id, r).calls);
        }
    };
    answer(s, &mut pending);
    let mut found = Vec::new();
    actions(root, String::new(), &mut found);
    for p in found.iter().take(16) {
        // Pointers into "props" of a summary node, or into an action's own steps, may name no
        // action once state changed: an error, never a panic.
        if let Ok(d) = s.dispatch(lib, &NoHost, Some(p), Some("f"), "x") {
            pending.extend(d.calls);
            answer(s, &mut pending);
        }
    }
    let _ = s.dispatch(lib, &NoHost, None, None, "x");
    s.set_field(None, "f", Value::Null, None);
    let _ = s.finish(lib, &NoHost);
}

#[test]
fn random_programs_never_panic_or_hang() {
    let cases: usize = std::env::var("GENUI_RANDOM_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let lib = library();
    let seeds = seeds();
    assert!(!seeds.is_empty());
    // A stack overflow aborts the process before `catch_unwind` can name the case:
    // GENUI_RANDOM_TRACE=1 prints each case first.
    let trace = std::env::var_os("GENUI_RANDOM_TRACE").is_some();
    // GENUI_RANDOM_ONLY=<case> runs one case.
    let only: Option<usize> = std::env::var("GENUI_RANDOM_ONLY")
        .ok()
        .and_then(|v| v.parse().ok());
    for case in 0..cases {
        if trace {
            eprintln!("case {case}");
        }
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (case as u64 + 1));
        let text = if case % 2 == 0 {
            let base = rng.pick(&seeds).clone();
            mutate(&mut rng, &base)
        } else {
            soup(&mut rng)
        };
        if only.is_some_and(|o| o != case) {
            continue;
        }
        if trace {
            eprintln!("input {text:?}");
        }
        let result = std::panic::catch_unwind(|| check(&lib, &text, case));
        if let Err(e) = result {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            panic!("case {case} failed: {msg}\ninput: {text:?}");
        }
    }
}

/// Arguments for the Intelligent UI functions: plausible ones, and the far ends of each type.
const ARGS: &[&str] = &[
    "0",
    "1",
    "-1",
    "2.5",
    "7",
    "500",
    "-0.0001",
    "10000",
    "1e9",
    "-1e9",
    "8640000000000000",
    "-8640000000000000",
    "1791581400000",
    "1.7976931348623157e308",
    "5e-324",
    "-1e999",
    "1e999",
    "(0 / 0)",
    "null",
    "true",
    r#""""#,
    r#""x""#,
    r#"",""#,
    r#""key""#,
    r#""a.b""#,
    r#""0""#,
    "\"\u{1F600}e\u{301}\"",
    r#""2026-10-09""#,
    r#""0000-01-01""#,
    r#""9999-12-31""#,
    r#""-271821-04-20T00:00:00Z""#,
    r#""+275760-09-13""#,
    r#""2026-02-30T23:59:59+14:00""#,
    r#""Fri, 09 Oct 2026 21:30:00 GMT""#,
    r#""1/2/é""#,
    r#""day""#,
    r#""week""#,
    r#""month""#,
    r#""year""#,
    r#""currency""#,
    r#""compact""#,
    r#""percent""#,
    r#""iso""#,
    r#""datetime""#,
    r#""avg""#,
    r#""max""#,
    r##""#1f2""##,
    r##""#é1234""##,
    r#""c""#,
    r#""km/h""#,
    "[]",
    r#"[1, 2, 2, "2", null]"#,
    "[[1, [2]], {a: {b: 1}}]",
    r#"[{key: "x", a: {b: 3}}, {key: 1}, {a: 2}]"#,
    r#"["2026-10-09", 0, 8640000000000000, "bad"]"#,
    "[1e308, -1e308]",
    "big",
    "rows",
    "{a: 1}",
];

#[test]
fn random_library_calls_never_panic_or_hang() {
    let cases = std::env::var("GENUI_RANDOM_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/libraries/intelligent-ui.json");
    let mut spec: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    spec["schema"]["$defs"]["Probe"] = serde_json::json!({"properties": {"value": {}}});
    spec["schema"]["properties"]["Probe"] = serde_json::json!({"$ref": "#/$defs/Probe"});
    // Any argument reaches any parameter, as with a library looser than upstream's.
    let functions = spec["schema"]["functions"].as_object_mut().unwrap();
    let mut arity = Vec::new();
    for (name, f) in functions.iter_mut() {
        let props = f["params"]["properties"].as_object_mut().unwrap();
        arity.push((name.clone(), props.len()));
        props.values_mut().for_each(|p| *p = serde_json::json!({}));
        f["returns"] = serde_json::json!({});
    }
    let lib = Library::from_value(&spec).unwrap();
    let env = Env::from_json(&serde_json::json!({
        "nowMs": 1791581400000u64, "seed": 9,
        "offsets": [[-5e15, -913.5], [0, 840], [1.7e12, -720], [1.8e12, 630]],
    }))
    .unwrap();
    for case in 0..cases {
        let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ (case as u64 + 1));
        let mut text = String::from(
            "big = @Range(0, 10000)\nrows = @Each(@Range(0, 300), \"i\", {key: i, a: {b: i % 7}})\n",
        );
        let calls = 1 + rng.below(3);
        for c in 0..calls {
            let (name, n) = rng.pick(&arity).clone();
            let args: Vec<String> = (0..n)
                .map(|_| match rng.below(8) {
                    // The result of an earlier call.
                    0 if c > 0 => format!("r{}", c - 1),
                    _ => rng.pick(ARGS).to_string(),
                })
                .collect();
            text += &format!("r{c} = @{name}({})\n", args.join(", "));
        }
        text += &format!("root = Probe([r{}])", calls - 1);
        let started = Instant::now();
        let result = std::panic::catch_unwind(|| {
            let host = StdHost::new(env.clone());
            let mut s = Stream::new();
            s.push(&text);
            let first = s.finish(&lib, &host);
            let size = first.root.to_string().len();
            assert!(size < 64 << 20, "{size} bytes");
            assert_eq!(first.root, s.finish(&lib, &host).root, "two renders differ");
        });
        assert!(result.is_ok(), "case {case}: {text}");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "case {case} took {:?}: {text}",
            started.elapsed()
        );
    }
}

const JSX_TOKENS: &[&str] = &[
    "<box>",
    "</box>",
    "<text>",
    "</text>",
    "<title size=\"xl\">",
    "</title>",
    "<slider value={n} onChange={setN} min={1} max={9}/>",
    "<button onClick={",
    "}>Go</button>",
    "<",
    "/>",
    ">",
    " a=",
    "\"",
    "'",
    "`",
    "${",
    "{",
    "}",
    "{@body ",
    "const [n, setN] = useState(1)",
    "const f = (x) => ",
    "const xs = [1, 2, 3]",
    "{#each xs as x, i}",
    "{/each}",
    "{#if n > 1}",
    "{:else}",
    "{:else if n}",
    "{/if}",
    "() => ",
    "x => ",
    "setN(n + 1)",
    "f(n)",
    "xs.map(",
    ".filter(x => x > 1)",
    ".reduce((a, b) => a + b, 0)",
    ".length",
    "...xs",
    "return ",
    "if (n) ",
    "; ",
    "(",
    ")",
    "[",
    "]",
    ", ",
    ": ",
    " ? ",
    " === ",
    " ?? ",
    " ** ",
    " - ",
    "?.",
    "null",
    "n",
    "x",
    "42",
    "\n",
    "\n\n",
    "# Plan ",
    "&lt;",
    "\\u{1F600}",
    "\u{1F600}",
    "é",
    "<!-- ",
    "-->",
    "/* ",
    "// ",
];

/// JSX pages: the same promises as `check`, and streaming gives what a batch render gives.
#[test]
fn random_jsx_never_panics_or_hangs() {
    let cases: usize = std::env::var("GENUI_RANDOM_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/libraries/intelligent-ui.json");
    let spec = fs::read_to_string(path).unwrap();
    let lib = Library::from_json(&spec.replacen('{', "{\"format\":\"jsx\",", 1)).unwrap();
    // The pages the JSX tests render are good starting points.
    let tests = include_str!("jsx.rs");
    let pages: Vec<&str> = tests
        .split("r#\"")
        .skip(1)
        .filter_map(|t| t.split("\"#").next())
        .filter(|t| !t.starts_with("root =") && !t.starts_with("$"))
        .collect();
    assert!(pages.len() > 5);
    for case in 0..cases {
        let mut rng = Rng(0xA24B_AED4_963E_E407 ^ (case as u64 + 1));
        let text = if case % 2 == 0 {
            let mut s: Vec<char> = rng.pick(&pages).chars().collect();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(s.len() + 1);
                let end = (at + rng.below(30)).min(s.len());
                match rng.below(3) {
                    0 => {
                        let ins: Vec<char> = rng.pick(JSX_TOKENS).chars().collect();
                        s.splice(at..at, ins);
                    }
                    1 => {
                        s.drain(at..end);
                    }
                    _ => {
                        let dup: Vec<char> = s[at..end].to_vec();
                        s.splice(at..at, dup);
                    }
                }
            }
            s.into_iter().collect()
        } else {
            (0..rng.below(50))
                .map(|_| *rng.pick(JSX_TOKENS))
                .collect::<String>()
        };
        let started = Instant::now();
        let result = std::panic::catch_unwind(|| {
            let host = StdHost::default();
            let mut s = Stream::new();
            let mid = text.char_indices().nth(text.chars().count() / 2);
            let (a, b) = text.split_at(mid.map_or(0, |(i, _)| i));
            s.push(a);
            s.render(&lib, &host);
            s.push(b);
            let done = s.finish(&lib, &host);
            let batch = render(&text, &lib, true, &host).0;
            assert_eq!(done.root, batch.root);
            assert_eq!(done.diagnostics, batch.diagnostics);
            assert!(batch.diagnostics.len() <= MAX_DIAGNOSTICS);
            // Names the lowering makes up stay inside.
            let shown = serde_json::to_string(&batch.unresolved).unwrap();
            assert!(!shown.contains('#'), "{shown}");
            let _ = repair_prompt(&text, &lib, &host);
            runtime(&lib, &mut s, &done.root);
        });
        assert!(result.is_ok(), "case {case}: {text:?}");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "case {case} took {:?}: {text:?}",
            started.elapsed()
        );
    }
}
