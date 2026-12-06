//! Incremental editing (section 7): merge a patch into a program by statement name.

use indexmap::IndexMap;

use crate::analyze::reach;
use crate::lexer::lex;
use crate::parser::{parse_statement, split, Expr};
use crate::prepare::prepare;

/// Merge `patch` (the model's reply, prose and fences allowed) into `current`. Call it once
/// the patch has finished streaming: earlier, a half-written `root` would remove statements.
pub fn merge(current: &str, patch: &str) -> String {
    let mut merged: IndexMap<String, (String, Expr)> = IndexMap::new();
    for (n, t, e) in statements(current) {
        merged.insert(n, (t, e));
    }
    for (n, t, e) in statements(patch) {
        if e == Expr::Null {
            merged.shift_remove(&n);
        } else {
            merged.insert(n, (t, e));
        }
    }
    if merged.contains_key("root") {
        let keep_always = |n: &str, e: &Expr| {
            n.starts_with('$') || matches!(e, Expr::Query(_) | Expr::Mutation(_))
        };
        let mut roots = vec!["root".to_string()];
        roots.extend(
            merged
                .iter()
                .filter(|(n, (_, e))| keep_always(n, e))
                .map(|(n, _)| n.clone()),
        );
        let (reached, _) = reach(roots, |n| merged.get(n).map(|(_, e)| e));
        merged.retain(|n, (_, e)| reached.contains(n) || keep_always(n, e));
    }
    merged
        .into_values()
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Each statement's name, source text and expression, with the parser's boundaries.
fn statements(text: &str) -> Vec<(String, String, Expr)> {
    let prepared = prepare(text);
    let lexed = lex(&prepared);
    split(&lexed.tokens, lexed.unterminated_string, true)
        .iter()
        .filter_map(|raw| {
            let (name, expr) = parse_statement(raw)?;
            Some((name, prepared[raw.start..raw.end].to_string(), expr))
        })
        .collect()
}
