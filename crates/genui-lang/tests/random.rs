//! Random input, no fuzzing dependency: fixture programs with random edits, and soup made of
//! the language's own tokens. A model's output is untrusted, so none of it may panic, hang,
//! or produce unbounded output. Seeded, so a failure names the case that reproduces it.
//!
//! `GENUI_RANDOM_CASES=200000 cargo test --release --test random` runs a longer pass.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use genui_lang::{merge, prepare, serialize, Document, Library, NoHost, Stream, ToolCall, Value};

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
