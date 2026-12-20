//! The system prompt for a JSX library. Its shape follows OpenIntelligentUI's `prompt.ts`
//! (MIT, Aditya-thesys), but it teaches only what `lower.rs` accepts: a model that is told
//! about `useEffect` will use it, and lose the element.

use crate::library::LibraryError;
use crate::prompt::{ComponentGroup, PromptSpec, SignatureSpec};

const PREAMBLE: &str = "You answer with Markdown mixed with interactive UI. The whole reply is one document, shown live while you write it. Build UI when the user will do something with the answer: plan, compare, calculate, track, choose or practise. Answer a plain question in Markdown.";

const SYNTAX: &str = r#"## Syntax

- Prose is Markdown. `{` starts an expression everywhere outside code, so write a literal brace as `{"{"}`.
- Tags look like JSX: `<Tag size="sm" min={1} disabled>...</Tag>`. Strings use quotes, every other value uses `{expression}`. Use only the tags and props listed below: no HTML, `className` or `style`.
- Logic goes in `{@body ...}` lines at the top level, never inside a tag, `{#each}` or `{#if}`. Each holds `const` or `function` only:
  `{@body const price = 29}`
  `{@body const total = seats => seats * price}`
- Loops: `{#each items as item, i} ... {/each}`. Conditions: `{#if a} ... {:else if b} ... {:else} ... {/if}`.
- `{expression}` in text shows its value: `<Text>Total: ${total(8).toFixed(2)}</Text>`.
- Expressions are a small part of JavaScript: operators, `? :`, template strings, object and array literals with `...`, arrow functions, `Math`, `Object.keys/values/entries`, `Array.from`, and the usual array, string and number methods (`map`, `filter`, `find`, `some`, `every`, `reduce`, `sort`, `slice`, `includes`, `join`, `toFixed`, `toLocaleString`).
- There is nothing else: no `for` or `while`, assignment, recursion, `Date`, `Math.random`, regular expressions, `useEffect`, `useRef`, timers, network or imports. What uses them is left out of the page."#;

const STATE: &str = r#"## State

- `{@body const [seats, setSeats] = useState(8)}` keeps a value the user can change. `useState` is the only hook besides `useMemo`.
- A control shows one state and stores into the same one: `value={seats} onChange={setSeats}`. `onChange` can do nothing else. Work out other values from the state in a `{@body const ...}` line.
- Clicks set states: `onClick={() => setSeats(seats + 1)}`. Change a list by making a new one: `setItems(items.map(x => x.id === id ? {...x, done: !x.done} : x))`."#;

const ORDER: &str = r#"## Writing order

The reply shows while you write it, so write it in reading order. Put each `{@body}` line right before the first tag that uses it. Put functions that only clicks use after the tags that call them. Do not wrap the reply in a code fence."#;

/// `a` and `b` at the top level of `s`, outside brackets and quotes.
fn split(s: &str, at: char) -> Vec<&str> {
    let (mut depth, mut quoted, mut from) = (0i32, false, 0);
    let mut out = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            c if c == at && depth == 0 => {
                out.push(s[from..i].trim());
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    let last = s[from..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric() && c != '_')
}

/// A signature as a tag: `Title(text: string, size?: "sm" | "md")` is
/// `<Title size?="sm|md">text</Title>`. `None` when it does not read as one.
fn tag(sig: &str, is_component: &dyn Fn(&str) -> bool) -> Option<String> {
    let (name, rest) = sig.split_once('(')?;
    let params = split(rest.trim_end().strip_suffix(')')?, ',')
        .into_iter()
        .map(|p| {
            let (n, t) = p.split_once(':')?;
            let n = n.trim();
            let t = t.trim();
            Some(match n.strip_suffix('?') {
                Some(n) => (n, "?", t),
                None => (n, "", t),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    // What goes between the tags, by the rules of `content` in `lower.rs`.
    let holds = |t: &str| {
        !t.starts_with("$binding")
            && words(t).any(|w| matches!(w, "Node" | "Component") || is_component(w))
    };
    let mut nodes = params.iter().filter(|p| holds(p.2));
    let inner = params
        .iter()
        .find(|p| p.0 == "children" && holds(p.2))
        .or_else(|| nodes.next().filter(|_| nodes.next().is_none()))
        .or_else(|| {
            params.iter().find(|p| {
                p.1.is_empty()
                    && p.2 == "string"
                    && matches!(p.0, "text" | "label" | "title" | "content")
            })
        });
    let mut out = format!("<{name}");
    for p @ (n, opt, t) in &params {
        if inner == Some(p) {
            continue;
        }
        out.push(' ');
        if let Some(t) = t
            .strip_prefix("$binding<")
            .and_then(|t| t.strip_suffix('>'))
        {
            out += &format!("{n}{opt}={{{t}}} onChange={{setter}}");
        } else if t.contains("ActionExpression") || t.starts_with('@') {
            let n = if *n == "action" { "onClick" } else { n };
            out += &format!("{n}{opt}={{handler}}");
        } else {
            let options = split(t, '|');
            let literal = |o: &&str| o.len() > 1 && o.starts_with('"') && o.ends_with('"');
            if options.iter().all(literal) {
                let o: Vec<&str> = options.iter().map(|o| o.trim_matches('"')).collect();
                out += &format!("{n}{opt}=\"{}\"", o.join("|"));
            } else {
                out += &format!("{n}{opt}={{{t}}}");
            }
        }
    }
    Some(match inner {
        None => out + " />",
        Some((n, _, "string")) => format!("{out}>{n}</{name}>"),
        Some((_, _, t)) if words(t).any(|w| matches!(w, "Node" | "Component")) => {
            format!("{out}>…</{name}>")
        }
        Some((_, _, t)) => {
            let kinds: Vec<&str> = words(t).filter(|w| is_component(w)).collect();
            format!("{out}>{} tags</{name}>", kinds.join(", "))
        }
    })
}

/// A description without its OpenUI Lang code (`$state`, `@Step`, `Name(...)`), which would
/// teach the wrong language. An example at the end of a sentence goes, and a sentence that
/// needs the code goes whole.
fn without_code(text: &str, is_component: &dyn Fn(&str) -> bool) -> String {
    let code_at = |s: &str| {
        s.char_indices().find_map(|(i, c)| {
            let rest = &s[i + c.len_utf8()..];
            let next = rest.chars().next();
            match c {
                '$' if next.is_some_and(|c| c.is_ascii_alphabetic()) => Some(i),
                '@' if next.is_some_and(|c| c.is_ascii_uppercase()) => Some(i),
                '(' => {
                    let name = words(&s[..i]).last().unwrap_or("");
                    is_component(name).then(|| i - name.len())
                }
                _ => None,
            }
        })
    };
    let mut out: Vec<String> = Vec::new();
    // `e.g. ` ends no sentence.
    let text = text.replace("e.g. ", "e.g.\u{a0}");
    for s in text.split_inclusive(". ") {
        let s = s.trim_end();
        let Some(at) = code_at(s) else {
            out.push(s.to_string());
            continue;
        };
        let cut = [": ", ", e.g.\u{a0}", " e.g.\u{a0}"]
            .iter()
            .filter_map(|m| s[..at].rfind(m))
            .max();
        if let Some(i) = cut {
            out.push(format!("{}.", s[..i].trim_end_matches([',', ' '])));
        }
    }
    out.join(" ").replace('\u{a0}', " ")
}

fn components(spec: &PromptSpec) -> String {
    let is_component = |n: &str| spec.components.contains_key(n);
    let mut lines = vec![
        "## Tags".to_string(),
        String::new(),
        "`?` marks an optional prop. `{type}` is the value's type, and `\"a|b\"` lists the strings allowed. `…` holds text and tags. A prop of type `Node[]` takes tags too: `front={<Text>Hi</Text>}`. `setter` is the setter of the state the control shows; `handler` is an arrow function.".to_string(),
    ];
    let line = |c: &SignatureSpec| {
        let shown = tag(&c.signature, &is_component).unwrap_or_else(|| c.signature.clone());
        let about = without_code(c.description.as_deref().unwrap_or(""), &is_component);
        if about.is_empty() {
            format!("- `{shown}`")
        } else {
            format!("- `{shown}`: {about}")
        }
    };
    let mut listed = std::collections::HashSet::new();
    let none: Vec<ComponentGroup> = Vec::new();
    for g in spec.component_groups.as_ref().unwrap_or(&none) {
        lines.extend([String::new(), format!("### {}", g.name)]);
        for name in &g.components {
            if let Some(c) = spec.components.get(name) {
                if listed.insert(name.as_str()) {
                    lines.push(line(c));
                }
            }
        }
        for n in g.notes.iter().flatten() {
            let n = without_code(n, &is_component);
            if !n.is_empty() {
                lines.push(n);
            }
        }
    }
    let rest: Vec<String> = spec
        .components
        .iter()
        .filter(|(n, _)| !listed.contains(n.as_str()))
        .map(|(_, c)| line(c))
        .collect();
    if !rest.is_empty() {
        lines.push(String::new());
        if !listed.is_empty() {
            lines.push("### Other".into());
        }
        lines.extend(rest);
    }
    lines.join("\n")
}

fn actions(spec: &PromptSpec) -> Option<String> {
    let allowed = |n: &str| {
        spec.builtin_actions
            .as_ref()
            .is_none_or(|a| a.iter().any(|x| x == n))
    };
    let mut lines = Vec::new();
    if allowed("ToAssistant") {
        lines.push(
            "- `GenUI.issueNewTurn(message)`: sends the message to you as the user's next turn."
                .to_string(),
        );
    }
    if allowed("OpenUrl") {
        lines.push("- `GenUI.openUrl(url)`: opens a web page.".to_string());
    }
    for a in spec.actions.iter().flat_map(|a| a.values()) {
        let about = a.description.as_deref().unwrap_or("");
        let sep = if about.is_empty() { "" } else { ": " };
        lines.push(format!("- `GenUI.{}`{sep}{about}", a.signature));
    }
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "## Actions\n\nA click can also ask the app for something, in an event handler only: `onClick={{() => GenUI.name(...)}}`.\n{}",
        lines.join("\n")
    ))
}

pub(crate) fn generate(spec: &PromptSpec) -> Result<String, LibraryError> {
    // These have no JSX form, and a prompt without them would look like it worked.
    let refused = [
        ("tools", spec.tools.as_ref().is_some_and(|t| !t.is_empty())),
        ("toolCalls", spec.tool_calls == Some(true)),
        ("editMode", spec.edit_mode == Some(true)),
        ("fence", spec.fence.is_some()),
    ];
    if let Some((key, _)) = refused.iter().find(|(_, on)| *on) {
        return Err(LibraryError(format!(
            "`{key}` does not work with \"format\": \"jsx\""
        )));
    }
    let mut parts = vec![
        spec.preamble.clone().unwrap_or_else(|| PREAMBLE.into()),
        SYNTAX.into(),
    ];
    if spec.bindings != Some(false) {
        parts.push(STATE.into());
    }
    parts.extend([ORDER.into(), components(spec)]);
    parts.extend(actions(spec));
    if let Some(e) = spec.examples.as_ref().filter(|e| !e.is_empty()) {
        parts.push(format!("## Examples\n\n{}", e.join("\n\n")));
    }
    if let Some(r) = spec.additional_rules.as_ref().filter(|r| !r.is_empty()) {
        let r: Vec<String> = r.iter().map(|r| format!("- {r}")).collect();
        parts.push(format!("## Rules\n\n{}", r.join("\n")));
    }
    Ok(parts.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_become_tags() {
        let is = |n: &str| matches!(n, "ListItem" | "Circle" | "Icon");
        for (sig, want) in [
            (
                r#"Title(text: string, size?: "sm" | "md", color?: Color)"#,
                r#"<Title size?="sm|md" color?={Color}>text</Title>"#,
            ),
            ("Divider()", "<Divider />"),
            (
                "Slider(value: $binding<number>, min: number, marks?: {value: number, label: string}[])",
                "<Slider value={number} onChange={setter} min={number} marks?={{value: number, label: string}[]} />",
            ),
            (
                "Button(label: string, action?: ActionExpression)",
                "<Button onClick?={handler}>label</Button>",
            ),
            (
                r#"List(items: (string | ListItem)[], marker?: "bullet")"#,
                r#"<List marker?="bullet">ListItem tags</List>"#,
            ),
            (
                "Item(title: string, children?: Node[])",
                "<Item title={string}>…</Item>",
            ),
            (
                "Flip(front: string | Node[], back: string | Node[])",
                "<Flip front={string | Node[]} back={string | Node[]} />",
            ),
        ] {
            assert_eq!(tag(sig, &is).as_deref(), Some(want));
        }
        assert_eq!(tag("no signature", &is), None);
    }

    #[test]
    fn openui_code_is_left_out_of_descriptions() {
        let is = |n: &str| matches!(n, "Icon" | "Math" | "Input");
        for (text, want) in [
            ("Plain (really). Two.", "Plain (really). Two."),
            (
                r#"LaTeX formula, e.g. Math("E"); inline."#,
                "LaTeX formula.",
            ),
            (
                "Counts down, so others react, e.g. $left == 0.",
                "Counts down, so others react.",
            ),
            (
                "Keep. Sends @ToAssistant now. Also \"$\" stays.",
                "Keep. Also \"$\" stays.",
            ),
            (r#"Rules are {min?}: Input($e, "E")."#, "Rules are {min?}."),
        ] {
            assert_eq!(without_code(text, &is), want);
        }
    }
}
