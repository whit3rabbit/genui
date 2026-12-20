//! The system prompt matches lang-core's byte for byte.

use std::fs;
use std::path::{Path, PathBuf};

use genui_lang::{prepare, system_prompt, Library};
use serde_json::{json, Value as Json};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn read_json(name: &str) -> Json {
    serde_json::from_str(&fs::read_to_string(fixture(name)).unwrap()).unwrap()
}

/// swift-lang's shared fixture: `generateSystemPrompt({ library: spec, promptOptions: { tools: spec.tools } })`.
#[test]
fn matches_lang_core_byte_for_byte() {
    let spec = read_json("prompt/expected-spec.json");
    let options = json!({ "tools": spec["tools"] });
    let got = system_prompt(&spec, &options).unwrap();
    let want = fs::read_to_string(fixture("prompt/expected-prompt.txt")).unwrap();
    if got != want {
        let at = got
            .bytes()
            .zip(want.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let lo = at.saturating_sub(80);
        panic!(
            "first difference at byte {at}\n--- got\n{}\n--- want\n{}",
            String::from_utf8_lossy(&got.as_bytes()[lo..(at + 80).min(got.len())]),
            String::from_utf8_lossy(&want.as_bytes()[lo..(at + 80).min(want.len())]),
        );
    }
}

/// The spec the prompt is made from is also one `Library` loads: one file for both.
#[test]
fn prompt_spec_is_a_library() {
    let spec = read_json("prompt/expected-spec.json");
    let lib = Library::from_value(&spec).unwrap();
    assert_eq!(lib.root.as_deref(), Some("Screen"));
    assert!(lib.components.contains_key("PassengerCount"));
}

fn card() -> Json {
    json!({
        "root": "Card",
        "components": { "Card": { "signature": "Card(children: Component[])", "description": "Root" } }
    })
}

#[test]
fn local_prompt_from_a_library_spec() {
    let p = system_prompt(&card(), &Json::Null).unwrap();
    assert!(p.contains("openui-lang"));
    assert!(p.contains("Card(children: Component[]) — Root"));
    assert!(!p.starts_with("]]>openui:config"));
    // No tools and no bindings: no expressions, no built-ins.
    assert!(!p.contains("## Built-in Functions"));
    assert!(!p.contains("Query"));
}

#[test]
fn bindings_without_tools_name_no_query() {
    let p = system_prompt(&card(), &json!({ "bindings": true })).unwrap();
    assert!(p.contains("IMPORTANT @Each rule"));
    assert!(p.contains("on data. Do NOT hardcode"));
    assert!(!p.contains("Query"));
    assert!(!p.contains("Col("));
    assert!(p.contains("3. Every $binding appears in at least one component or expression."));
}

#[test]
fn options_and_modes() {
    let p = system_prompt(
        &card(),
        &json!({
            "preamble": "You draw UI for the app.",
            "editMode": true,
            "inlineMode": true,
            "examples": ["root = Card([])"],
            "additionalRules": ["Keep it short."]
        }),
    )
    .unwrap();
    assert!(p.starts_with("You draw UI for the app.\n\n## Syntax Rules"));
    assert!(p.contains("## Examples\n\nroot = Card([])\n\n"));
    assert!(p.contains("## Edit Mode"));
    assert!(p.contains("## Inline Mode"));
    assert!(p.ends_with("\n\n- Keep it short."));
}

#[test]
fn a_fence_moves_every_first_line_rule_inside_it() {
    let options = |fence: Json| {
        json!({
            "bindings": true,
            "inlineMode": true,
            "fence": fence,
            "preamble": "P.",
            "examples": ["root = Card([])\n"],
            "toolExamples": ["root = Card([a])", "Here it is:\n\n```ui\nroot = Card([])\n```"]
        })
    };
    let plain = system_prompt(&card(), &options(Json::Null)).unwrap();
    assert!(plain.contains("\nAlways write the root = Card(...) statement first"));
    assert!(plain.contains("1. root = Card(...) is the FIRST line"));
    assert!(plain.contains("## Examples\n\nroot = Card([])\n"));

    let p = system_prompt(&card(), &options(json!("ui"))).unwrap();
    assert!(!p.contains("FIRST line") && !p.contains("\nAlways write the root"));
    assert!(p.starts_with("P.\n"), "the host's own preamble stays");
    assert!(p.contains("Inside the ```ui block, always write the root = Card(...) statement"));
    assert!(p.contains("1. If the reply has a program, it is inside one ```ui block"));
    // The bare example is fenced; the one that shows its own fence is not fenced twice.
    assert!(p.contains(
        "## Examples\n\n```ui\nroot = Card([])\n```\n\n```ui\nroot = Card([a])\n```\n\nHere it is:\n\n```ui\nroot = Card([])\n```\n"
    ));
    assert!(!p.contains("```openui-lang"));

    for bad in [
        "",
        "a b",
        "ui\n",
        "`",
        "```ui",
        "a.b",
        "c++",
        "\u{e9}",
        "openui-js",
    ] {
        let e = system_prompt(&card(), &options(json!(bad))).unwrap_err();
        assert!(e.to_string().contains("fence"), "{bad:?}: {e}");
    }
    // Every accepted name is one `prepare` takes the program out of.
    for good in ["ui", "openui-lang", "my_ui", "UI2"] {
        assert!(system_prompt(&card(), &options(json!(good))).is_ok());
        let reply = format!("Here:\n\n```{good}\nroot = Card([])\n```");
        assert_eq!(prepare(&reply), "root = Card([])", "{good}");
    }
}

/// With no preamble of the host's own, nothing in the prompt may forbid the fence.
#[test]
fn a_fence_reaches_the_default_preamble_and_edit_mode() {
    let options = |fence: Json| json!({ "editMode": true, "fence": fence });
    let plain = system_prompt(&card(), &options(Json::Null)).unwrap();
    assert!(plain.contains("ENTIRE response") && !plain.contains("inside one"));
    let p = system_prompt(&card(), &options(json!("ui"))).unwrap();
    assert!(
        !p.contains("ENTIRE response") && !p.contains("no markdown"),
        "{p}"
    );
    assert!(p.contains("Put the openui-lang code in one ```ui fenced block."));
    assert!(p.contains("\nOutput ONLY statements that changed or are new, inside one ```ui block."));
}

/// Only the program of an example goes in the block.
#[test]
fn a_fence_wraps_only_the_program_of_an_example() {
    for (example, want) in [
        // An answer with no card must not teach the model to fence prose.
        ("Paris is the capital.", "Paris is the capital."),
        (
            "Example 1:\n\nroot = Card([])",
            "Example 1:\n\n```ui\nroot = Card([])\n```",
        ),
        // Backticks inside a string are not a fence.
        (
            "root = Card([\"type ``` here\"])",
            "```ui\nroot = Card([\"type ``` here\"])\n```",
        ),
        (
            "root = Card([\"a\n```js\nx\n```\nb\"])",
            "```ui\nroot = Card([\"a\n```js\nx\n```\nb\"])\n```",
        ),
    ] {
        let p = system_prompt(&card(), &json!({ "fence": "ui", "examples": [example] })).unwrap();
        assert!(
            p.contains(&format!("## Examples\n\n{want}\n\n")),
            "{example:?}: {p}"
        );
    }
}

#[test]
fn custom_actions_without_action_props() {
    let mut lib = card();
    lib["actions"] = json!({ "Share": { "signature": "Share(text: string)" } });
    let p = system_prompt(&lib, &Json::Null).unwrap();
    assert!(p.contains(
        "## Action — Button Behavior\n\nPass one step, or Action([...]) with several steps, as a button's action.\n\nAvailable steps:\n- @Share(text: string)"
    ));
}

#[test]
fn ungrouped_components_go_under_other() {
    let lib = json!({
        "root": "A",
        "components": { "A": { "signature": "A()" }, "B": { "signature": "B()" } },
        "componentGroups": [ { "name": "Main", "components": ["A", "Missing"] } ]
    });
    let p = system_prompt(&lib, &Json::Null).unwrap();
    assert!(p.contains("### Main\nA()\n\n### Other\nB()"));
}

#[test]
fn bad_specs_are_errors_not_panics() {
    assert!(system_prompt(&json!([]), &Json::Null).is_err());
    assert!(system_prompt(&card(), &json!("x")).is_err());
    assert!(system_prompt(&json!({ "components": { "A": {} } }), &Json::Null).is_err());
}

#[test]
fn conformance_library_prompt() {
    let lib = read_json("1.0/library.json");
    let p = system_prompt(&lib, &Json::Null).unwrap();
    assert!(p.contains("Stack(children: any[], direction?: \"row\" | \"column\")"));
}

fn button_card() -> Json {
    json!({
        "root": "Card",
        "components": {
            "Card": { "signature": "Card(children: Component[])" },
            "Button": { "signature": "Button(label: string, action?: ActionExpression)" }
        }
    })
}

/// A host whose `@ToAssistant` works differently says so by declaring the step itself: the
/// library's `actions` line then stands in place of OpenUI's.
#[test]
fn an_action_can_replace_a_built_in_steps_text() {
    let opts = json!({
        "bindings": true,
        "builtinActions": ["Set", "Reset"],
        "actions": { "ToAssistant": {
            "signature": "ToAssistant(message: string)",
            "description": "Fills the message box; the person decides whether to send it"
        } }
    });
    let p = system_prompt(&button_card(), &opts).unwrap();
    assert_eq!(p.matches("- @ToAssistant(").count(), 1, "{p}");
    assert!(p.contains("- @ToAssistant(message: string) \u{2014} Fills the message box"));
    assert!(p.contains("available steps (@Set, @Reset, @ToAssistant)"));
    for gone in [
        "context?: any",
        "hidden data",
        "automatically send their label",
    ] {
        assert!(!p.contains(gone), "{gone}");
    }
}

/// A host that runs only some steps can say so, and the prompt then names no other.
#[test]
fn builtin_actions_limits_the_documented_steps() {
    let opts = json!({ "bindings": true, "builtinActions": ["ToAssistant", "Set", "Reset"] });
    let p = system_prompt(&button_card(), &opts).unwrap();
    assert!(!p.contains("OpenUrl"), "{p}");
    assert!(!p.contains("@Run"), "{p}");
    for step in ["@ToAssistant(message", "@Set(variable", "@Reset(variable"] {
        assert!(p.contains(step), "missing {step}");
    }
    assert!(
        p.contains("available steps (@ToAssistant, @Set, @Reset)"),
        "{p}"
    );
    assert!(p.contains("automatically send their label"));

    // Without @ToAssistant the intro names no step, and the implicit label send goes too.
    let p = system_prompt(
        &button_card(),
        &json!({ "bindings": true, "builtinActions": ["Set"] }),
    )
    .unwrap();
    assert!(!p.contains("ToAssistant") && !p.contains("OpenUrl"), "{p}");
    assert!(p.contains("Pass one @-prefixed step bare, or put several steps in Action([...])."));

    // The flags still apply: listing @Run does not document it without tool calls.
    let p = system_prompt(
        &button_card(),
        &json!({ "builtinActions": ["Run", "ToAssistant"] }),
    )
    .unwrap();
    assert!(!p.contains("@Run"));
}

#[test]
fn builtin_actions_default_and_unknown_names() {
    let all = system_prompt(&button_card(), &json!({ "bindings": true })).unwrap();
    let listed = system_prompt(
        &button_card(),
        &json!({ "bindings": true, "builtinActions": ["Run", "ToAssistant", "OpenUrl", "Set", "Reset"] }),
    )
    .unwrap();
    assert_eq!(all, listed, "listing every step is the default");
    assert!(all.contains("simple nav"));

    let err = system_prompt(&button_card(), &json!({ "builtinActions": ["OpenURL"] })).unwrap_err();
    assert!(
        err.to_string().contains("unknown step \"OpenURL\""),
        "{err}"
    );
}
