//! Model output is untrusted: every limit refuses or stops, never hangs or truncates silently.

use std::time::{Duration, Instant};

use genui_lang::{render, Library, NoHost, MAX_SOURCE_BYTES};

fn lib() -> Library {
    Library::from_json(
        r#"{"root":"Stack","schema":{"$defs":{
            "Stack":{"properties":{"children":{"type":"array"}},"required":["children"]},
            "Text":{"properties":{"text":{"type":"string"}},"required":["text"]}}}}"#,
    )
    .unwrap()
}

#[test]
fn oversized_reply_is_refused_whole() {
    let text = format!("root = Stack([Text(\"{}\")])", "x".repeat(MAX_SOURCE_BYTES));
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(r.root.is_null());
    assert_eq!(r.errors[0].code, "limit-exceeded");
}

#[test]
fn runaway_evaluation_stops_with_runtime_error() {
    // 100^3 = 10^6 template evaluations, five times the step budget.
    let hundred = format!("[{}]", vec!["1"; 100].join(","));
    let text = format!(
        "n = {hundred}\nbig = @Each(n, \"a\", @Each(n, \"b\", @Each(n, \"c\", 1)))\n\
        root = Stack([Text(\"\" + @Count(big))])"
    );
    let text = text.as_str();
    let started = Instant::now();
    let (r, _) = render(text, &lib(), true, &NoHost);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn deep_nesting_drops_the_statement() {
    let text = format!(
        "root = Stack([Text(\"ok\")])\nx = {}1{}",
        "[".repeat(10_000),
        "]".repeat(10_000)
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert_eq!(r.root["props"]["children"][0]["props"]["text"], "ok");
}

#[test]
fn reference_fan_out_is_linear() {
    // Each statement references the next one twice: 2^40 paths without memoization.
    let mut text = String::from("root = Stack([s0])\n");
    for i in 0..40 {
        text.push_str(&format!("s{i} = Stack([s{}, s{}])\n", i + 1, i + 1));
    }
    text.push_str("s40 = Text(\"leaf\")\n");
    let started = Instant::now();
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(r.root.is_object());
}

/// Runs `f` on a 2 MiB stack, Rust's default for spawned threads and smaller than a host's
/// main thread, so a recursion bug shows up here first.
fn small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn long_reference_chain_stops_with_runtime_error() {
    small_stack(|| {
        let mut text = String::from("root = Stack([s0])\n");
        for i in 0..4000 {
            text.push_str(&format!("s{i} = Stack([s{}])\n", i + 1));
        }
        text.push_str("s4000 = Text(\"leaf\")\n");
        let (r, _) = render(&text, &lib(), true, &NoHost);
        assert!(
            r.errors.iter().any(|e| e.code == "runtime-error"),
            "{:?}",
            r.errors
        );
    });
}

#[test]
fn set_value_that_contains_its_own_action_terminates() {
    // Found by tests/random.rs (case 8450): summarizing the @Set evaluated `root`, whose
    // button holds the same @Set.
    small_stack(|| {
        let lib = Library::from_json(
            r##"{"root":"Stack","schema":{"$defs":{
            "Stack":{"properties":{"children":{"type":"array"}},"required":["children"]},
            "Button":{"properties":{"label":{"type":"string"},"action":{"$ref":"#/$defs/ActionExpression"}},"required":["label"]},
            "ActionExpression":{}}}}"##,
        )
        .unwrap();
        let text = "root = Stack([Button(\"Pick\", @Set($sel, root))])";
        let (r, _) = render(text, &lib, true, &NoHost);
        assert!(r.root.is_object());
    });
}
