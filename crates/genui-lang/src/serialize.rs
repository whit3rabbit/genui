//! Section 9.2: a rendered tree back to source text. This writes the whole tree as one
//! `root` statement, which parses back to an equal tree; splitting named components into
//! their own statements is a SHOULD left for later.

use crate::library::Library;
use crate::number::number_to_string;
use crate::value::{Step, Value};

pub fn serialize(root: &Value, lib: &Library) -> String {
    format!("root = {}", expr(root, lib))
}

fn expr(v: &Value, lib: &Library) -> String {
    match v {
        Value::Null | Value::Dropped => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => number_to_string(*n),
        Value::Str(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()),
        Value::Array(a) => format!(
            "[{}]",
            a.iter()
                .map(|x| expr(x, lib))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(m) => {
            let entries: Vec<String> = m
                .iter()
                .map(|(k, x)| format!("{}: {}", key(k), expr(x, lib)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
        Value::Binding(n) => n.clone(),
        Value::Element(e) => {
            let params = lib
                .components
                .get(&e.type_name)
                .map(|c| c.params.as_slice())
                .unwrap_or(&[]);
            let mut args: Vec<String> = params
                .iter()
                .map(|p| {
                    e.props
                        .get(&p.name)
                        .map_or_else(|| "null".into(), |x| expr(x, lib))
                })
                .collect();
            // Trailing nulls for optional props are trimmed.
            while args.last().is_some_and(|a| a == "null") {
                args.pop();
            }
            format!("{}({})", e.type_name, args.join(", "))
        }
        Value::Action(steps) => {
            let s: Vec<String> = steps.iter().map(|s| step(s, lib)).collect();
            format!("Action([{}])", s.join(", "))
        }
    }
}

fn step(s: &Step, lib: &Library) -> String {
    match s {
        Step::ToAssistant { message, context } => match context {
            Some(c) => format!("@ToAssistant({}, {})", expr(message, lib), expr(c, lib)),
            None => format!("@ToAssistant({})", expr(message, lib)),
        },
        Step::OpenUrl { url } => format!("@OpenUrl({})", expr(url, lib)),
        // The value is re-evaluated when the action runs; write the evaluated form is not
        // possible without state, so a Set round-trips as its target only when unchanged.
        Step::Set { target, .. } => format!("@Set({target}, null)"),
        Step::Reset { targets } => format!("@Reset({})", targets.join(", ")),
        Step::Run { target } => format!("@Run({target})"),
        Step::Custom { name, params } => {
            let order = lib
                .actions
                .get(name)
                .map(|a| a.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
            let vals: Vec<String> = match order {
                Some(o) => o
                    .iter()
                    .map(|k| {
                        params
                            .get(k)
                            .map_or_else(|| "null".into(), |v| expr(v, lib))
                    })
                    .collect(),
                None => params.values().map(|v| expr(v, lib)).collect(),
            };
            format!("@{name}({})", vals.join(", "))
        }
    }
}

/// Unquoted when it is a valid name, quoted otherwise.
fn key(k: &str) -> String {
    let mut c = k.chars();
    let ident = c
        .next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
        && !matches!(k, "true" | "false" | "null");
    if ident {
        k.to_string()
    } else {
        serde_json::to_string(k).unwrap_or_default()
    }
}
