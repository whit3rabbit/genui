//! Model output is untrusted: every limit refuses or stops, never hangs or truncates silently.

use std::time::{Duration, Instant};

use genui_lang::{render, Library, NoHost, Value, MAX_SOURCE_BYTES};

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
    let e = r
        .errors
        .iter()
        .find(|e| e.code == "limit-exceeded")
        .expect("dropping the statement is reported");
    assert_eq!(e.statement_id.as_deref(), Some("x"));
}

/// The rendered JSON, for checking how much a reply produced.
fn out_len(r: &genui_lang::Rendered) -> usize {
    serde_json::to_string(&r.root).unwrap().len()
}

#[test]
fn string_doubling_is_bounded() {
    // Before strings were budgeted, 341 bytes like these rendered a 16 MiB string, and
    // a few more doublings exhausted memory.
    let mut text = String::from("root = Stack([Text(s30)])\ns0 = \"xxxxxxxxxxxxxxxx\"\n");
    for i in 1..=30 {
        text.push_str(&format!("s{i} = s{} + s{}\n", i - 1, i - 1));
    }
    let started = Instant::now();
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(
        out_len(&r) <= 2 * genui_lang::eval::MAX_STRING_BYTES,
        "{}",
        out_len(&r)
    );
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn a_long_literal_repeated_by_each_is_bounded() {
    // 1000 copies of a 100 KB literal would be 100 MB of output.
    let ones = format!("[{}]", vec!["1"; 1000].join(","));
    let text = format!(
        "root = Stack(big)\nn = {ones}\nbig = @Each(n, \"a\", Text(\"{}\"))",
        "y".repeat(100_000)
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(out_len(&r) < 32 << 20, "{}", out_len(&r));
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn state_defaults_share_one_budget() {
    // Each default costs about 10,000 steps; 100 of them are five times the budget, which
    // used to be granted to each default separately.
    let hundred = format!("[{}]", vec!["1"; 100].join(","));
    let mut text = format!("root = Stack([Text(\"ok\")])\nn = {hundred}\n");
    for i in 0..100 {
        text.push_str(&format!(
            "$d{i} = @Count(@Each(n, \"a\", @Each(n, \"b\", 1)))\n"
        ));
    }
    let (r, state) = render(&text, &lib(), true, &NoHost);
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
    assert!(!matches!(state["$d0"], Value::Null), "{:?}", state["$d0"]);
    assert!(matches!(state["$d99"], Value::Null), "{:?}", state["$d99"]);
}

#[test]
fn an_array_past_the_limit_is_reported() {
    let items = format!("[{}]", vec!["1"; genui_lang::eval::MAX_ARRAY + 1].join(","));
    let text = format!("root = Stack([Text(\"\" + @Count(big))])\nbig = {items}");
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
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

/// `s0` is 64 bytes; each `s<i>` doubles it, so `s<k>` is `64 << k` bytes.
fn doubled(k: usize) -> String {
    let mut t = format!("s0 = \"{}\"\n", "x".repeat(64));
    for i in 1..=k {
        t.push_str(&format!("s{i} = s{} + s{}\n", i - 1, i - 1));
    }
    t
}

#[test]
fn a_state_read_costs_its_size() {
    // Reading a 16 KiB default once per item rendered 164 MB without an error.
    let text = format!(
        "root = Stack(big)\n$s = s8\n{}n = [{}]\nbig = @Each(n, \"a\", Text($s))\n",
        doubled(8),
        vec!["1"; 10_000].join(",")
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(out_len(&r) < 32 << 20, "{}", out_len(&r));
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn a_set_inside_each_pays_for_its_loop_variables() {
    // Each @Set copied the outer 16 KiB item: 10,000 copies, 514 MB resident, no error.
    let text = format!(
        "root = Stack([Text(\"\" + @Count(big))])\n{}n = [{}]\nA = [s8]\n\
         big = @Each(A, \"a\", @Each(n, \"b\", @Set($x, 1)))\n",
        doubled(8),
        vec!["1"; 10_000].join(",")
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn a_default_cut_by_a_size_limit_is_reported() {
    let text = format!(
        "root = Stack([Text(\"ok\")])\n$a = [{}]\n{}$t = s14 + s14\n",
        vec!["1"; genui_lang::eval::MAX_ARRAY + 1].join(","),
        doubled(14)
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    let named = |n: &str| {
        r.errors
            .iter()
            .any(|e| e.code == "runtime-error" && e.statement_id.as_deref() == Some(n))
    };
    assert!(named("$a") && named("$t"), "{:?}", r.errors);
}

#[test]
fn a_deep_default_does_not_claim_the_budget_ran_out() {
    let mut text =
        String::from("root = Stack([Text($later)])\n$deep = c0\n$later = \"still here\"\n");
    for i in 0..200 {
        text.push_str(&format!("c{i} = c{}\n", i + 1));
    }
    text.push_str("c200 = 1\n");
    let (r, state) = render(&text, &lib(), true, &NoHost);
    assert!(matches!(&state["$later"], Value::Str(s) if s == "still here"));
    let e = r
        .errors
        .iter()
        .find(|e| e.statement_id.as_deref() == Some("$deep"))
        .expect("the depth limit is reported");
    assert!(e.message.contains("deeper"), "{}", e.message);
}

#[test]
fn a_deep_statement_still_streaming_is_not_reported_yet() {
    let text = format!("root = Stack([Text(\"ok\")])\nx = {}1", "(".repeat(200));
    let (r, _) = render(&text, &lib(), false, &NoHost);
    assert!(
        !r.errors.iter().any(|e| e.code == "limit-exceeded"),
        "{:?}",
        r.errors
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(
        r.errors.iter().any(|e| e.code == "limit-exceeded"),
        "{:?}",
        r.errors
    );
}

#[test]
fn sorting_long_strings_is_budgeted() {
    // 100 strings of 32 KiB took 3.4 s to sort, with no error: every comparison folded
    // both strings again.
    let items: Vec<String> = (0..100).map(|i| format!("(\"{i}\" + s9)")).collect();
    let text = format!(
        "root = Stack([Text(\"\" + @Count(q))])\n{}arr = [{}]\nq = @Sort(arr, \"\")\n",
        doubled(9),
        items.join(",")
    );
    let started = Instant::now();
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(
        r.errors.iter().any(|e| e.code == "runtime-error"),
        "{:?}",
        r.errors
    );
}

#[test]
fn sorting_many_short_rows_fits_the_budget() {
    let rows: Vec<String> = (0..genui_lang::eval::MAX_ARRAY)
        .map(|i| format!("{{n: \"r{}\"}}", (i * 7919) % 10_000))
        .collect();
    let text = format!(
        "root = Stack([Text(\"\" + @Count(q))])\nrows = [{}]\nq = @Sort(rows, \"n\")\n",
        rows.join(",")
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.root["props"]["children"][0]["props"]["text"], "10000");
}

#[test]
fn sort_with_a_mixed_order_keeps_every_item() {
    // Numbers compare as numbers, the rest as text: "2" < "10" < "1a" < "2". The sort must
    // not panic on that and must not lose items.
    let items: Vec<String> = (0..2000u32)
        .map(|i| {
            let r = i.wrapping_mul(2_654_435_761) % 97;
            match r % 3 {
                0 => format!("\"{r}\""),
                1 => format!("\"{r}a\""),
                _ => format!("{r}"),
            }
        })
        .collect();
    let text = format!(
        "root = Stack([Text(\"\" + @Count(q))])\narr = [{}]\nq = @Sort(arr, \"\")\n",
        items.join(",")
    );
    let (r, _) = render(&text, &lib(), true, &NoHost);
    assert_eq!(r.root["props"]["children"][0]["props"]["text"], "2000");
}

/// Runs on a 2 MiB thread: hosts render on threads smaller than the main one.
fn on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn long_operator_chains_are_refused() {
    // Each operator puts a level on top of the tree without nesting. 20,000 of them (40 KB)
    // overflowed the stack, which ends the host's process.
    on_small_stack(|| {
        for unit in ["+1", ".b", "[0]", " ? 1 : a", " && a", "*a+1"] {
            for n in [600, 20_000, 150_000] {
                let n = n.min(500_000 / unit.len());
                let text = format!("root = Stack([Text(\"ok\")])\nx = a{}", unit.repeat(n));
                let (r, _) = render(&text, &lib(), true, &NoHost);
                assert_eq!(r.root["props"]["children"][0]["props"]["text"], "ok");
                assert!(
                    r.errors
                        .iter()
                        .any(|e| e.code == "limit-exceeded" || e.code == "runtime-error"),
                    "{unit} {n}: {:?}",
                    r.errors
                );
            }
        }
        // Chains inside brackets inside chains add up.
        let mut text = String::from("a");
        for _ in 0..90 {
            text = format!("({text}{})", "+1".repeat(90));
        }
        let (r, _) = render(
            &format!("root = Stack([Text(\"ok\")])\nx = {text}"),
            &lib(),
            true,
            &NoHost,
        );
        assert!(r.errors.iter().any(|e| e.code == "limit-exceeded"));
    });
}

fn jsx_lib() -> Library {
    let spec = include_str!("../../../docs/libraries/intelligent-ui.json");
    Library::from_json(&spec.replacen('{', "{\"format\":\"jsx\",", 1)).unwrap()
}

#[test]
fn jsx_input_is_bounded() {
    // The longest text the parser takes, of every shape that nests, chains, repeats or sends
    // it back to read again.
    let fill = |unit: &str| unit.repeat(500_000 / unit.len());
    let mut cases = vec![String::new()];
    for unit in [
        "<box>",
        "</box>",
        "<box><text>a</text>",
        "<",
        "<a ",
        "<box a={",
        "<box a={}",
        "{",
        "{;\n",
        "{a}",
        "{(",
        "{(a",
        "({a:",
        "{[",
        "{{a:",
        "{a=>",
        "{a(",
        "{`${",
        "`",
        "`a` ",
        "` `` ",
        "``` ",
        "{!",
        "{-",
        "{a?",
        "{a?b:",
        "{a.b",
        "{a+",
        "{<a>",
        "{#if a}",
        "{#each a as b}",
        "{/if}",
        "{:else if a}",
        "{@body ",
        "{@body const a=1}",
        "&amp;",
        "<!--",
        "<text>{\"",
        "{@body if(a)",
        "{@body const {a:",
        "{a\u{e9}\u{2028}",
        "<text>\n </text>",
        "<box {",
        "<box a=\"",
    ] {
        cases.push(fill(unit));
        cases.push(format!("<box>{{{}", fill(unit)));
        cases.push(format!("<text>a</text>{{@body const x = {}", fill(unit)));
    }
    for unit in [
        "+1", ".b", "[0]", "(1)", "&&a", "**2", "?.b", "??a", "===1", ",a",
    ] {
        cases.push(format!("<text>{{a{}}}</text>", fill(unit)));
        cases.push(format!("<text>{{a{}}}</text>", unit.repeat(400)));
    }
    // Functions that copy each other twice, and bodies with many statements.
    let mut twice = String::from("{@body const f0 = x => x + x}");
    for i in 1..40 {
        twice += &format!("{{@body const f{i} = x => f{0}(x) + f{0}(x + 1)}}", i - 1);
    }
    cases.push(format!("{twice}<text>{{f39(1)}}</text>"));
    cases.push(format!(
        "{{@body const f = x => {{ {} return 1 }}}}<text>{{f(1)}}</text>",
        "if (x > 1) return 2;".repeat(20_000)
    ));
    cases.push(format!(
        "{{#if a}}a{}{{/if}}",
        "{:else if a}b".repeat(30_000)
    ));
    // Nested as deep as is allowed, with a loop at each level.
    cases.push(format!(
        "{}<text>x</text>{}",
        "{#each [1, 2] as x}<box>".repeat(40),
        "</box>{/each}".repeat(40)
    ));
    let threads: Vec<_> = cases
        .chunks(cases.len().div_ceil(8))
        .map(|c| {
            let c = c.to_vec();
            std::thread::Builder::new()
                .stack_size(2 << 20)
                .spawn(move || {
                    let lib = jsx_lib();
                    for text in c {
                        for final_ in [false, true] {
                            let started = Instant::now();
                            let (r, _) = render(&text, &lib, final_, &NoHost);
                            let head: String = text.chars().take(60).collect();
                            assert!(
                                started.elapsed() < Duration::from_secs(10),
                                "{head} took {:?}",
                                started.elapsed()
                            );
                            assert!(out_len(&r) < 16 << 20, "{head}: {}", out_len(&r));
                        }
                    }
                })
                .unwrap()
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

#[test]
fn jsx_growth_is_budgeted() {
    let lib = jsx_lib();
    for text in [
        "<text>{\"x\".repeat(1e9)}</text>",
        "<text>{\"x\".padStart(1e9)}</text>",
        "<text>{Array(1e9).length}</text>",
        "<text>{Array.from({length: 9999}, () => \"x\".repeat(9999)).join()}</text>",
        "<text>{Array(9999).fill(\"x\".repeat(1e6)).length}</text>",
        "{@body const a = \"x\".repeat(1000)}<text>{a.replaceAll(\"\", a).replaceAll(\"x\", a)}</text>",
        "{@body const a = Array(9999).fill(1)}<text>{[...a, ...a].length}</text>",
        "{@body const a = Array(9999).fill(1)}<text>{a.map(() => a.map(() => a)).length}</text>",
        "{@body const a = Array(9999).keys()}<text>{[...a].sort((x, y) => y - x)[0]}</text>",
        "{@body const a = Array(999).fill(1)}<text>{a.reduce((s, x) => s + s + \"ab\", \"\")}</text>",
    ] {
        let started = Instant::now();
        let (r, _) = render(text, &lib, true, &NoHost);
        assert!(started.elapsed() < Duration::from_secs(10), "{text}");
        assert!(out_len(&r) < 4 << 20, "{text}: {}", out_len(&r));
        assert!(
            r.errors.iter().any(|e| e.code == "runtime-error"),
            "{text}: {:?}",
            r.errors
        );
    }
}
