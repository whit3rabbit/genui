//! Asks a model to correct its own reply. The answer holds only the changed statements, and
//! the host applies it with `merge`.

use crate::diagnostics::clip;
use crate::error::OpenUIError;
use crate::eval::Host;
use crate::jsx::Format;
use crate::library::Library;

/// Most problems in one request. A small model does worse with a long list, and one cause
/// often gives several entries.
const MAX_PROBLEMS: usize = 8;

/// The next user message for a model whose finished reply `text` has problems, or `None` when
/// the page is as the model wrote it. Pass the host the page is rendered with: a function
/// it does not implement is reported as a problem.
///
/// When nothing in `text` could be used the message asks for the whole program, and the
/// answer replaces `text` instead of being merged into it. So it does for a JSX library.
pub fn repair_prompt(text: &str, lib: &Library, host: &dyn Host) -> Option<String> {
    let (r, _) = crate::render(text, lib, true, host);
    let jsx = lib.format == Format::Jsx;
    // `merge` reads OpenUI Lang only, so a JSX page is always written again.
    let whole = jsx
        || r.errors.iter().any(|e| {
            e.code == "parse-failed" || (e.code == "limit-exceeded" && e.statement_id.is_none())
        });

    // Diagnostics first: a dropped statement is usually the cause of the errors after it.
    let mut problems: Vec<String> = r
        .diagnostics
        .iter()
        .filter(|d| d.severity == "error")
        .map(|d| {
            let what = if d.text.is_empty() {
                d.message.clone()
            } else {
                format!("{}: {}", one_line(&d.text), d.message)
            };
            line(d.statement_id.as_deref(), &what, d.hint.as_deref())
        })
        .collect();
    problems.extend(
        r.errors
            .iter()
            .filter(|e| e.severity != Some("warning"))
            .map(error_line),
    );
    problems.extend(r.unresolved.iter().map(|n| {
        line(
            Some(n),
            "used, but never defined",
            Some("define it, or remove what uses it"),
        )
    }));
    if problems.is_empty() {
        return None;
    }

    let mut out = String::from("The interface you wrote has problems:\n\n");
    for (i, p) in problems.iter().take(MAX_PROBLEMS).enumerate() {
        out += &format!("{}. {p}\n", i + 1);
    }
    out += if jsx {
        "\nWrite the whole reply again in the same format, with these problems corrected. \
         No explanation."
    } else if whole {
        "\nWrite the whole program again in OpenUI Lang, one `name = expression` per line, \
         starting with `root`. No explanation."
    } else {
        "\nReply with only the statements that change, in OpenUI Lang, one `name = expression` \
         per line. Keep their names. Statements you leave out stay as they are. No explanation."
    };
    Some(out)
}

fn error_line(e: &OpenUIError) -> String {
    let at = match (&e.component, &e.path) {
        (Some(c), Some(p)) if !p.is_empty() => format!("{c} {p}: "),
        (Some(c), _) => format!("{c}: "),
        _ => String::new(),
    };
    line(
        e.statement_id.as_deref(),
        &format!("{at}{}", e.message),
        e.hint.as_deref(),
    )
}

fn line(id: Option<&str>, what: &str, hint: Option<&str>) -> String {
    let mut s = id.map_or_else(String::new, |n| format!("`{}`: ", clip(n)));
    // Messages may quote the reply, whose strings are unbounded.
    s += &what.chars().take(400).collect::<String>();
    if let Some(h) = hint {
        s += ". ";
        s += &h.chars().take(400).collect::<String>();
    }
    s
}

/// Quoted source, on one line so it cannot look like another item of the list.
fn one_line(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    format!("`{}`", words.join(" "))
}
