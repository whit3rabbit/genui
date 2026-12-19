//! Every entry point, called through the same symbols C calls.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::ptr;

use genui_ffi::*;
use serde_json::Value as Json;

fn library_json() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../genui-lang/tests/fixtures/1.0/library.json"
    ))
    .unwrap()
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn last_error() -> String {
    let n = unsafe { genui_last_error(ptr::null_mut(), 0) };
    let mut buf = vec![0 as c_char; n + 1];
    unsafe { genui_last_error(buf.as_mut_ptr(), buf.len()) };
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// Takes a returned string and frees it.
fn take(p: *mut c_char) -> String {
    assert!(!p.is_null());
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { genui_string_free(p) };
    s
}

fn json(p: *mut c_char) -> Json {
    serde_json::from_str(&take(p)).unwrap()
}

fn library() -> *mut GenuiLibrary {
    let mut lib = ptr::null_mut();
    let spec = c(&library_json());
    assert_eq!(
        unsafe { genui_library_new(spec.as_ptr(), &mut lib) },
        GENUI_OK
    );
    lib
}

#[test]
fn library_errors_name_the_problem() {
    let mut lib = ptr::null_mut();
    let bad = c("{not json");
    assert_eq!(
        unsafe { genui_library_new(bad.as_ptr(), &mut lib) },
        GENUI_ERR_JSON
    );
    assert!(last_error().starts_with("spec_json:"));
    let empty = c("{}");
    assert_eq!(
        unsafe { genui_library_new(empty.as_ptr(), &mut lib) },
        GENUI_ERR_LIBRARY
    );
    assert!(lib.is_null());
    assert_eq!(
        unsafe { genui_library_new(ptr::null(), &mut lib) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    // A success clears the previous message.
    let l = library();
    assert_eq!(last_error(), "");
    unsafe { genui_library_free(l) };
}

#[test]
fn prompt_and_render() {
    let lib = library();
    let mut out = ptr::null_mut();
    assert_eq!(
        unsafe { genui_prompt(lib, ptr::null(), &mut out) },
        GENUI_OK
    );
    assert!(take(out).contains("## Component Signatures"));

    let text = c("root = Card(\"Hi\", [Text(\"x\")])");
    assert_eq!(
        unsafe { genui_render(lib, text.as_ptr(), true, &mut out) },
        GENUI_OK
    );
    let r = json(out);
    assert_eq!(r["root"]["type"], "Card");
    assert_eq!(r["errors"], Json::Array(vec![]));
    assert!(r["state"].is_object());
    unsafe { genui_library_free(lib) };
}

#[test]
fn stream_with_split_utf8_and_user_state() {
    let lib = library();
    let mut s = ptr::null_mut();
    assert_eq!(unsafe { genui_stream_new(lib, &mut s) }, GENUI_OK);
    // The stream keeps the library alive.
    unsafe { genui_library_free(lib) };

    let text = "$sel = \"a\"\nroot = Card(\"Café\", [Text($sel)])".as_bytes();
    let cut = text.iter().position(|b| *b == 0xC3).unwrap() + 1; // inside "é"
    let mut out = ptr::null_mut();
    for part in [&text[..cut], &text[cut..]] {
        assert_eq!(
            unsafe { genui_stream_push(s, part.as_ptr(), part.len()) },
            GENUI_OK
        );
        assert_eq!(unsafe { genui_stream_render(s, &mut out) }, GENUI_OK);
        let _ = json(out);
    }
    let name = c("$sel");
    let value = c("\"picked\"");
    assert_eq!(
        unsafe { genui_stream_set_state(s, name.as_ptr(), value.as_ptr()) },
        GENUI_OK
    );
    assert_eq!(unsafe { genui_stream_finish(s, &mut out) }, GENUI_OK);
    let r = json(out);
    assert_eq!(r["root"]["props"]["title"], "Café");
    assert_eq!(r["state"]["$sel"], "picked");

    let bad = [0xFFu8];
    assert_eq!(
        unsafe { genui_stream_push(s, bad.as_ptr(), 1) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    let not_state = c("sel");
    assert_eq!(
        unsafe { genui_stream_set_state(s, not_state.as_ptr(), value.as_ptr()) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    unsafe { genui_stream_free(s) };
}

#[test]
fn stream_refuses_past_the_size_limit() {
    let lib = library();
    let mut s = ptr::null_mut();
    unsafe { genui_stream_new(lib, &mut s) };
    let big = vec![b'x'; genui_lang::MAX_SOURCE_BYTES];
    assert_eq!(
        unsafe { genui_stream_push(s, big.as_ptr(), big.len()) },
        GENUI_OK
    );
    assert_eq!(
        unsafe { genui_stream_push(s, big.as_ptr(), 1) },
        GENUI_ERR_LIMIT
    );
    unsafe {
        genui_stream_free(s);
        genui_library_free(lib);
    }
}

#[test]
fn a_push_after_finish_counts_only_the_new_reply() {
    let lib = library();
    let mut s = ptr::null_mut();
    unsafe { genui_stream_new(lib, &mut s) };
    let big = vec![b' '; genui_lang::MAX_SOURCE_BYTES - 8];
    assert_eq!(
        unsafe { genui_stream_push(s, big.as_ptr(), big.len()) },
        GENUI_OK
    );
    let mut out = ptr::null_mut();
    assert_eq!(unsafe { genui_stream_finish(s, &mut out) }, GENUI_OK);
    take(out);
    // The finished reply is cleared by this push, so it must not count toward the limit.
    let next = b"root = Stack([])";
    assert_eq!(
        unsafe { genui_stream_push(s, next.as_ptr(), next.len()) },
        GENUI_OK,
        "{}",
        last_error()
    );
    unsafe {
        genui_stream_free(s);
        genui_library_free(lib);
    }
}

#[test]
fn environment() {
    unsafe {
        let spec = c(
            r#"{"root": "T", "schema": {"$defs": {"T": {"properties": {"v": {}}}}, "functions": {"Today": {"params": {"properties": {}}, "returns": {"type": "string"}}}}}"#,
        );
        let (mut lib, mut s, mut out) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        assert_eq!(genui_library_new(spec.as_ptr(), &mut lib), GENUI_OK);
        assert_eq!(genui_stream_new(lib, &mut s), GENUI_OK);
        let text = b"root = T(@Today())";
        assert_eq!(genui_stream_push(s, text.as_ptr(), text.len()), GENUI_OK);
        assert_eq!(genui_stream_finish(s, &mut out), GENUI_OK);
        assert_eq!(json(out)["errors"][0]["code"], "runtime-error");

        // 21:30 UTC is already the next day at +05:30.
        let env = c(r#"{"nowMs": 1791581400000, "offsets": [[0, 330]]}"#);
        assert_eq!(genui_stream_set_env(s, env.as_ptr()), GENUI_OK);
        assert_eq!(genui_stream_finish(s, &mut out), GENUI_OK);
        assert_eq!(json(out)["root"]["props"]["v"], "2026-10-10");

        for (bad, code) in [
            ("{", GENUI_ERR_JSON),
            ("[]", GENUI_ERR_INVALID_ARGUMENT),
            (r#"{"offsets": [[0]]}"#, GENUI_ERR_INVALID_ARGUMENT),
        ] {
            assert_eq!(genui_stream_set_env(s, c(bad).as_ptr()), code, "{bad}");
        }
        assert_eq!(
            genui_stream_set_env(s, ptr::null()),
            GENUI_ERR_INVALID_ARGUMENT
        );
        // A refused environment changes nothing.
        assert_eq!(genui_stream_finish(s, &mut out), GENUI_OK);
        assert_eq!(json(out)["root"]["props"]["v"], "2026-10-10");
        genui_stream_free(s);
        genui_library_free(lib);
    }
}

#[test]
fn diagnostics_and_repair() {
    unsafe {
        let lib = library();
        let bad = c("root = Card(\"A\", [t])\nt = Text(\"\" + (1 + 2)^3)");
        let mut out = ptr::null_mut();
        assert_eq!(genui_render(lib, bad.as_ptr(), true, &mut out), GENUI_OK);
        let r = json(out);
        assert_eq!(r["diagnostics"][0]["code"], "skipped-character");
        assert_eq!(r["diagnostics"][0]["statementId"], "t");

        assert_eq!(genui_repair_prompt(lib, bad.as_ptr(), &mut out), GENUI_OK);
        let p = take(out);
        assert!(p.contains("`t`") && p.contains("power"), "{p}");

        let good = c("root = Card(\"A\", [])");
        assert_eq!(genui_repair_prompt(lib, good.as_ptr(), &mut out), GENUI_OK);
        assert_eq!(take(out), "");
        assert_eq!(
            genui_repair_prompt(lib, ptr::null(), &mut out),
            GENUI_ERR_INVALID_ARGUMENT
        );
        genui_library_free(lib);
    }
}

#[test]
fn merge_and_validate() {
    let mut out = ptr::null_mut();
    let cur = c("root = Card(\"A\", [t])\nt = Text(\"old\")");
    let patch = c("t = Text(\"new\")");
    assert_eq!(
        unsafe { genui_merge(cur.as_ptr(), patch.as_ptr(), &mut out) },
        GENUI_OK
    );
    assert!(take(out).contains("t = Text(\"new\")"));

    let check = |value: &str, rules: &str| {
        let (v, r) = (c(value), c(rules));
        let mut out = ptr::null_mut();
        assert_eq!(
            unsafe { genui_validate(v.as_ptr(), r.as_ptr(), &mut out) },
            GENUI_OK
        );
        json(out)
    };
    assert_eq!(check("\"a@b.co\"", r#"{"email": true}"#)["result"], "valid");
    assert_eq!(check("\"\"", r#"{"required": true}"#)["rule"], "required");
    assert_eq!(
        check("\"a\"", r#"{"pattern": "(?=a)"}"#)["result"],
        "unchecked"
    );
}

#[test]
fn null_handles_and_outputs_are_refused() {
    let mut out = ptr::null_mut();
    let t = c("root = Card(\"x\")");
    assert_eq!(
        unsafe { genui_render(ptr::null(), t.as_ptr(), true, &mut out) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    let lib = library();
    assert_eq!(
        unsafe { genui_render(lib, t.as_ptr(), true, ptr::null_mut()) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe { genui_stream_render(ptr::null_mut(), &mut out) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    unsafe {
        genui_string_free(ptr::null_mut());
        genui_library_free(ptr::null_mut());
        genui_stream_free(ptr::null_mut());
        genui_library_free(lib);
    }
}

fn finished_stream(lib: *mut GenuiLibrary, src: &str) -> *mut GenuiStream {
    let mut s = ptr::null_mut();
    assert_eq!(unsafe { genui_stream_new(lib, &mut s) }, GENUI_OK);
    assert_eq!(
        unsafe { genui_stream_push(s, src.as_ptr(), src.len()) },
        GENUI_OK
    );
    let mut out = ptr::null_mut();
    assert_eq!(unsafe { genui_stream_finish(s, &mut out) }, GENUI_OK);
    take(out);
    s
}

#[test]
fn runtime_queries_mutations_and_fields() {
    let lib = library();
    let s = finished_stream(
        lib,
        "$title = \"Bug\"\nt = Query(\"list\", {}, {n: 0})\nm = Mutation(\"create\", {title: $title})\nroot = Stack([Metric(\"N\", t.n), Form(\"f\", [Input(\"note\", \"Note\")]), Button(\"Go\", Action([@Run(m), @ToAssistant(\"Done\")]))])",
    );
    let mut out = ptr::null_mut();

    // The query is due once.
    assert_eq!(unsafe { genui_stream_tool_calls(s, &mut out) }, GENUI_OK);
    let due = json(out);
    assert_eq!(due["calls"][0]["tool"], "list");
    assert_eq!(due["queries"]["t"]["loading"], true);
    let qid = due["calls"][0]["id"].as_u64().unwrap();
    assert_eq!(unsafe { genui_stream_tool_calls(s, &mut out) }, GENUI_OK);
    assert_eq!(json(out)["calls"], serde_json::json!([]));
    let result = c("{\"n\": 4}");
    assert_eq!(
        unsafe { genui_stream_tool_result(s, qid, result.as_ptr(), ptr::null(), &mut out) },
        GENUI_OK
    );
    take(out);
    assert_eq!(unsafe { genui_stream_finish(s, &mut out) }, GENUI_OK);
    assert_eq!(
        json(out)["root"]["props"]["children"][0]["props"]["value"],
        4
    );

    // A field in a form, then a click that runs the mutation and suspends.
    let (form, name, value, ct) = (c("f"), c("note"), c("\"hi\""), c("input"));
    assert_eq!(
        unsafe {
            genui_stream_set_field(s, form.as_ptr(), name.as_ptr(), value.as_ptr(), ct.as_ptr())
        },
        GENUI_OK
    );
    let pointer = c("/props/children/2/props/action");
    assert_eq!(
        unsafe { genui_stream_dispatch(s, pointer.as_ptr(), form.as_ptr(), ptr::null(), &mut out) },
        GENUI_OK
    );
    let d = json(out);
    assert_eq!(d["events"], serde_json::json!([]));
    assert_eq!(d["calls"][0]["kind"], "mutation");
    assert_eq!(d["calls"][0]["args"]["title"], "Bug");
    let mid = d["calls"][0]["id"].as_u64().unwrap();
    let ok = c("{\"id\": 1}");
    assert_eq!(
        unsafe { genui_stream_tool_result(s, mid, ok.as_ptr(), ptr::null(), &mut out) },
        GENUI_OK
    );
    let d = json(out);
    assert_eq!(d["events"][0]["humanFriendlyMessage"], "Done");
    assert_eq!(d["events"][0]["formName"], "f");
    assert_eq!(d["events"][0]["formState"]["f"]["note"]["value"], "hi");

    // A component with no action.
    let label = c("Hello");
    assert_eq!(
        unsafe { genui_stream_dispatch(s, ptr::null(), ptr::null(), label.as_ptr(), &mut out) },
        GENUI_OK
    );
    assert_eq!(json(out)["events"][0]["humanFriendlyMessage"], "Hello");

    // Refused: no action at the pointer, both or neither of result and error, a null name.
    let nowhere = c("/props/children/0");
    assert_eq!(
        unsafe { genui_stream_dispatch(s, nowhere.as_ptr(), ptr::null(), ptr::null(), &mut out) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    assert!(last_error().contains("no action"));
    let err = c("boom");
    assert_eq!(
        unsafe { genui_stream_tool_result(s, 1, ok.as_ptr(), err.as_ptr(), &mut out) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe { genui_stream_tool_result(s, 1, ptr::null(), ptr::null(), &mut out) },
        GENUI_ERR_INVALID_ARGUMENT
    );
    let bad = c("{");
    assert_eq!(
        unsafe { genui_stream_tool_result(s, 1, bad.as_ptr(), ptr::null(), &mut out) },
        GENUI_ERR_JSON
    );
    // An unknown id is ignored.
    assert_eq!(
        unsafe { genui_stream_tool_result(s, 999, ptr::null(), err.as_ptr(), &mut out) },
        GENUI_OK
    );
    take(out);
    assert_eq!(
        unsafe { genui_stream_set_field(s, ptr::null(), ptr::null(), value.as_ptr(), ptr::null()) },
        GENUI_ERR_INVALID_ARGUMENT
    );

    // Invalidate makes the query due again.
    let t = c("t");
    assert_eq!(unsafe { genui_stream_invalidate(s, t.as_ptr()) }, GENUI_OK);
    assert_eq!(unsafe { genui_stream_tool_calls(s, &mut out) }, GENUI_OK);
    let again = json(out);
    assert_eq!(again["calls"][0]["statement"], "t");
    assert_eq!(again["queries"]["t"]["refetching"], true);
    assert_eq!(
        unsafe { genui_stream_invalidate(ptr::null_mut(), t.as_ptr()) },
        GENUI_ERR_INVALID_ARGUMENT
    );

    unsafe { genui_stream_free(s) };
    unsafe { genui_library_free(lib) };
}

/// `"format": "jsx"` in the spec reaches every call that takes the library.
#[test]
fn a_jsx_library() {
    let spec = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/libraries/intelligent-ui.json"
    ))
    .unwrap();
    let spec = c(&spec.replacen('{', "{\"format\":\"jsx\",", 1));
    let mut lib = ptr::null_mut();
    assert_eq!(
        unsafe { genui_library_new(spec.as_ptr(), &mut lib) },
        GENUI_OK
    );
    let mut out = ptr::null_mut();
    assert_eq!(
        unsafe { genui_prompt(lib, ptr::null(), &mut out) },
        GENUI_OK,
        "{}",
        last_error()
    );
    assert!(take(out).contains("<Slider value={number}"));

    let page = "{@body const [n, setN] = useState(2)}<text>{n * 29}</text>";
    let text = c(page);
    let mut out = ptr::null_mut();
    assert_eq!(
        unsafe { genui_render(lib, text.as_ptr(), true, &mut out) },
        GENUI_OK
    );
    let r = json(out);
    assert_eq!(r["root"]["props"]["children"][0]["props"]["text"], "58");
    assert_eq!(r["state"]["$n"], 2);
    assert_eq!(r["diagnostics"], serde_json::json!([]));

    let bad = c("<text>{fetch(1)}</text>");
    let mut out = ptr::null_mut();
    assert_eq!(
        unsafe { genui_repair_prompt(lib, bad.as_ptr(), &mut out) },
        GENUI_OK
    );
    assert!(take(out).contains("whole reply"));
    unsafe { genui_library_free(lib) };
}

/// A page that reads the clock is not the model's mistake: the app sets it on the stream.
#[test]
fn a_repair_needs_no_clock() {
    let spec = c(include_str!("../../../docs/libraries/intelligent-ui.json"));
    let mut lib = ptr::null_mut();
    assert_eq!(
        unsafe { genui_library_new(spec.as_ptr(), &mut lib) },
        GENUI_OK
    );
    for (page, fine) in [
        (
            "root = Col([Text(@FormatDate(@Today(), \"date\")), Text(\"\" + @Random(1, 6))])",
            true,
        ),
        ("root = Col([Text(@Nope(@Today()))])", false),
    ] {
        let text = c(page);
        let mut out = ptr::null_mut();
        assert_eq!(
            unsafe { genui_repair_prompt(lib, text.as_ptr(), &mut out) },
            GENUI_OK
        );
        let p = take(out);
        assert_eq!(p.is_empty(), fine, "{p}");
        assert!(!p.contains("did not set"), "{p}");
    }
    unsafe { genui_library_free(lib) };
}
