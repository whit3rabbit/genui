//! What the parser drops or cuts must be reported (`Rendered::diagnostics`), and
//! `repair_prompt` must turn it into a request `merge` can apply.

use genui_lang::{merge, render, repair_prompt, Diagnostic, Library, NoHost, Rendered, Stream};

const SPEC: &str = r##"{
  "root": "Col",
  "components": {
    "Col": {"signature": "Col(children: any[])"},
    "Text": {"signature": "Text(text: any)"}
  },
  "schema": {"$defs": {
    "Col": {"properties": {"children": {"type": "array", "items": {}}}, "required": ["children"]},
    "Text": {"properties": {"text": {}}, "required": ["text"]}
  }}
}"##;

fn lib() -> Library {
    Library::from_json(SPEC).unwrap()
}

fn run(src: &str) -> Rendered {
    render(src, &lib(), true, &NoHost).0
}

/// Diagnostics of `value` used as the number a page shows.
fn of(value: &str) -> Vec<Diagnostic> {
    run(&format!("root = Col([Text(r)])\nr = {value}")).diagnostics
}

#[track_caller]
fn one(value: &str, code: &str) -> Diagnostic {
    let d = of(value);
    assert_eq!(d.len(), 1, "{value}: {d:?}");
    assert_eq!(d[0].code, code, "{value}: {d:?}");
    assert_eq!(d[0].statement_id.as_deref(), Some("r"));
    d[0].clone()
}

#[test]
fn a_value_cut_short_is_reported() {
    let d = one("(1 + 2)^3", "trailing-tokens");
    assert_eq!((d.text.as_str(), d.severity), ("^3", "error"));
    assert!(d.hint.unwrap().contains("power"));
    one("2 ^ 3 + 1", "trailing-tokens");
    one("1 2 3", "trailing-tokens");
    let d = one("`a ${b}`", "trailing-tokens");
    assert!(d.hint.unwrap().contains("`+`"));
    // The value is whole, so nothing is lost.
    assert_eq!(one("5,", "trailing-tokens").severity, "warning");
}

#[test]
fn a_skipped_character_that_joins_two_values_is_reported() {
    // Reads as `2 - 3`: no token is left over.
    let d = one("2 ^ -3", "skipped-character");
    assert_eq!(d.severity, "error");
    assert!(d.message.contains("`^`"));
    let d = one("\u{201c}hello\u{201d}", "skipped-character");
    assert!(d.hint.unwrap().contains("straight quotes"));
    assert_eq!(one("50\u{20ac}", "skipped-character").severity, "warning");
    for fine in ["5;", "5\u{a0}", "\"a ^ b\"", "5 // ^ is fine here"] {
        assert_eq!(of(fine), vec![], "{fine}");
    }
}

#[test]
fn a_dropped_statement_is_reported() {
    for (v, hint) in [
        ("2 ** 3", "power"),
        ("1 === 1 ? 5 : 6", "`==`"),
        ("@Each([1, 2], x => x * 2)", "@Each"),
        ("[Math.max(1, 2)]", "@Max"),
        ("= 3", ""),
    ] {
        let d = one(v, "statement-dropped");
        assert!(d.hint.unwrap_or_default().contains(hint), "{v}");
    }
    let d = run("const root = Col([])").diagnostics;
    assert_eq!(d[0].code, "statement-dropped");
    assert_eq!(d[0].statement_id.as_deref(), Some("root"));
    assert!(d[0].hint.as_deref().unwrap().contains("const"));
}

#[test]
fn lost_arguments_are_reported_once() {
    for (v, hint) in [
        ("(3.14159).toFixed(2)", "@Round"),
        ("[1, 2].map(x => x * 2)", "@Each"),
        ("[1, 2].map(x => x * 2", "@Each"),
        ("Math.round(2.5)", "@Round"),
        ("Round(2.5)", "@Round"),
        ("total(2.5)", "@Name"),
        ("[Math.round(1), 2]", "@Round"),
    ] {
        let d = one(v, "lost-arguments");
        assert!(d.hint.unwrap().contains(hint), "{v}");
    }
}

#[test]
fn prose_and_correct_programs_give_none() {
    let src = "Here is your page (as asked) \u{2014} enjoy!\n\nroot = Col([Text(r)])\nr = @Round(2 * 3.5)\n";
    assert_eq!(run(src).diagnostics, vec![]);
}

#[test]
fn a_later_definition_clears_an_earlier_one() {
    let src = "root = Col([Text(r)])\nr = (1 + 2)^3\nr = 27";
    assert_eq!(run(src).diagnostics, vec![]);
}

#[test]
fn held_back_while_the_statement_streams() {
    let lib = lib();
    let mut s = Stream::new();
    s.push("root = Col([Text(r)])\nr = (1 + 2)^3");
    assert_eq!(s.render(&lib, &NoHost).diagnostics, vec![]);
    s.push("\nx = 1");
    assert_eq!(s.render(&lib, &NoHost).diagnostics.len(), 1);
    assert_eq!(s.finish(&lib, &NoHost).diagnostics.len(), 1);
}

#[test]
fn the_list_and_its_texts_are_bounded() {
    let mut src = String::from("root = Col([])\n");
    for i in 0..500 {
        src += &format!("s{i} = 1 2 \"{}\"\n", "\u{e9}".repeat(500));
    }
    let d = run(&src).diagnostics;
    assert_eq!(d.len(), 50);
    assert!(d[..49].iter().all(|d| d.text.chars().count() <= 120));
    assert_eq!(d[49].code, "limit-exceeded");
    assert!(d[49].message.contains("451"), "{}", d[49].message);
}

#[test]
fn diagnostics_survive_a_reply_with_no_statements() {
    let r = run("root = = Col([])");
    assert_eq!(r.errors[0].code, "parse-failed");
    assert_eq!(r.diagnostics[0].code, "statement-dropped");
}

#[test]
fn a_repair_reply_is_applied_with_merge() {
    let src = "root = Col([Text(r), Text(gone), Txt(\"a\")])\nr = (1 + 2)^3";
    let p = repair_prompt(src, &lib(), &NoHost).unwrap();
    for part in ["`r`", "^3", "`gone`", "Txt", "only the statements"] {
        assert!(p.contains(part), "{part} in {p}");
    }
    let fixed = merge(src, "root = Col([Text(r)])\nr = 3 * 3 * 3");
    assert_eq!(repair_prompt(&fixed, &lib(), &NoHost), None);
    assert_eq!(
        run(&fixed).root["props"]["children"][0]["props"]["text"],
        27
    );
}

#[test]
fn a_repair_prompt_is_short_and_asks_for_everything_when_nothing_parsed() {
    let p = repair_prompt("Sorry, I cannot.", &lib(), &NoHost).unwrap();
    assert!(p.contains("whole program"), "{p}");
    let mut src = String::from("root = Col([])\n");
    for i in 0..500 {
        src += &format!("s{i} = 1 2 \"{}\"\n", "x".repeat(500));
    }
    let p = repair_prompt(&src, &lib(), &NoHost).unwrap();
    assert!(p.len() < 4000, "{}", p.len());
    assert!(p.contains("\n8. ") && !p.contains("\n9. "), "{p}");
}

#[test]
fn warnings_alone_need_no_repair() {
    assert_eq!(repair_prompt("root = Col([]),", &lib(), &NoHost), None);
}
