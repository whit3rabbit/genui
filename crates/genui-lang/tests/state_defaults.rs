//! OpenUI Lang 1.1, section 5.1: what a `$state` default may read.

use genui_lang::{Library, StdHost, Stream};
use serde_json::{json, Value as Json};

fn states(src: &str) -> Json {
    let lib = Library::from_value(&json!({"schema": {
        "$defs": {"T": {"type": "object", "properties": {"v": {}}}},
        "functions": {"Upper": {"params": {"type": "object",
            "properties": {"text": {"type": "string"}}, "required": ["text"]},
            "returns": {"type": "string"}}}
    }}))
    .unwrap();
    let mut s = Stream::new();
    s.push(src);
    s.finish(&lib, &StdHost::default());
    let m = s
        .state()
        .iter()
        .map(|(k, v)| (k.clone(), v.to_plain_json()));
    Json::Object(m.collect())
}

#[test]
fn a_default_reads_earlier_states_and_plain_statements() {
    assert_eq!(
        states("$a = 2\n$b = $a * rate\nrate = 10\n$c = [$b, {n: @Sum([$a, $b])}]\nroot = T($c)"),
        json!({"$a": 2, "$b": 20, "$c": [20, {"n": 22}]})
    );
}

#[test]
fn a_later_state_reads_as_null() {
    assert_eq!(
        states("$a = $b\n$b = 5\nroot = T([$a, $undeclared])"),
        json!({"$a": null, "$b": 5, "$undeclared": null})
    );
}

#[test]
fn queries_library_functions_and_actions_read_as_null() {
    assert_eq!(
        states(
            "q = Query(\"t\", {}, {n: 1})\n$a = q.n\n$b = @Upper(\"x\")\n\
             $c = @ToAssistant(\"hi\")\nroot = T([$a, $b, $c])"
        ),
        json!({"$a": null, "$b": null, "$c": null})
    );
}

#[test]
fn a_default_does_not_follow_what_it_read() {
    let lib = Library::from_value(&json!({"schema": {"$defs": {"T": {"properties": {"v": {}}}}}}))
        .unwrap();
    let mut s = Stream::new();
    s.push("$price = 100\n$tax = $price * 0.5\ntotal = $price + $tax\nroot = T(total)");
    s.finish(&lib, &StdHost::default());
    s.set_state("$price", genui_lang::Value::Num(200.0));
    let r = s.finish(&lib, &StdHost::default());
    // The plain statement follows the price; the default does not.
    assert_eq!(r.root["props"]["v"], 250);
}
