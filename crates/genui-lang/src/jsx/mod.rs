//! A second way to write a page: Markdown with JSX-like tags and a little JavaScript, as
//! ChatGPT's Intelligent UI is reported to use. OpenAI has not published that format, so this
//! follows what others found, and is in no way certified. See docs/JSX.md.
//!
//! The text becomes the same statements an OpenUI Lang page has. A library chooses it with
//! `"format": "jsx"`; it is never guessed from the text.

mod lower;
mod parse;
pub(crate) mod prompt;

use crate::diagnostics::{clip, Collector, Diagnostic};
use crate::library::{Library, LibraryError};
use crate::parser::{BinOp, Expr};
use serde_json::Value as Json;

/// How a library's pages are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    OpenUi,
    Jsx,
}

impl Format {
    /// A library spec's `format` key. A name that is not known is an error: read as OpenUI
    /// Lang, every page would fail.
    pub(crate) fn of(spec: &Json) -> Result<Self, LibraryError> {
        match spec.get("format") {
            None | Some(Json::Null) => Ok(Self::OpenUi),
            Some(Json::String(s)) if s == "openui" => Ok(Self::OpenUi),
            Some(Json::String(s)) if s == "jsx" => Ok(Self::Jsx),
            Some(f) => Err(LibraryError(format!(
                "unknown format {f} (known: \"openui\", \"jsx\")"
            ))),
        }
    }
}

/// What JavaScript has and OpenUI Lang does not, as [`Expr::Js`]. No OpenUI text can name
/// these. Names held here are local variables, and contain a `#`, as no written name can.
#[derive(Debug, Clone, PartialEq)]
pub enum JsOp {
    /// Elements in one flat list, without null, true and false.
    Children,
    /// Children as one text.
    Text,
    /// A template string.
    Concat,
    /// `[value, text]`: elements stay, and a string or number is drawn as `text`.
    Show(String),
    /// `[value, body]`
    Let(String),
    /// `[list, body]`, with the item and its index.
    Iter(Iter, String, String),
    /// `[list, start, body]`, with the result so far, the item and its index.
    Reduce(String, String, String),
    /// `[list, order]`, with the two items to compare.
    SortBy(String, String),
    /// `[...a, ...b]`
    Spread,
    /// `{...a, ...b}`
    Merge,
    /// `{[key]: value}`
    Entry,
    /// The value itself. Keeps a state from being read as a binding.
    Value,
    /// `===`. Objects are equal when their content is.
    Same,
    /// `??`
    Coalesce,
    Compare(BinOp),
    /// `a[i]`
    Get,
    Math(&'static str),
    /// A method, with what it is called on first, or a conversion.
    Call(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Iter {
    Map,
    FlatMap,
    Filter,
    Some,
    Every,
    Find,
    FindIndex,
}

/// Methods without a callback, and the operation each is (`eval/js.rs`).
const METHODS: [(&str, &str); 30] = [
    ("includes", "includes"),
    ("indexOf", "indexOf"),
    ("join", "join"),
    ("slice", "slice"),
    ("concat", "concat"),
    ("reverse", "reverse"),
    ("toReversed", "reverse"),
    ("sort", "sort"),
    ("toSorted", "sort"),
    ("at", "at"),
    ("flat", "flat"),
    ("fill", "fill"),
    ("keys", "indexes"),
    ("split", "split"),
    ("trim", "trim"),
    ("toUpperCase", "toUpperCase"),
    ("toLowerCase", "toLowerCase"),
    ("startsWith", "startsWith"),
    ("endsWith", "endsWith"),
    ("padStart", "padStart"),
    ("padEnd", "padEnd"),
    ("repeat", "repeat"),
    ("charAt", "charAt"),
    ("replace", "replace"),
    ("replaceAll", "replaceAll"),
    ("localeCompare", "localeCompare"),
    ("toFixed", "toFixed"),
    ("toString", "String"),
    ("toLocaleString", "toLocaleString"),
    ("trimEnd", "trimEnd"),
];

pub(crate) struct Parsed {
    pub stmts: Vec<(String, Expr)>,
    pub diagnostics: Vec<Diagnostic>,
    pub incomplete: bool,
    /// A limit that cost part of the page.
    pub limit: Option<&'static str>,
    /// Nothing but white space.
    pub blank: bool,
}

/// Models often put the whole reply in a code fence.
fn unfence(text: &str) -> &str {
    let t = text.trim();
    let Some((first, rest)) = t.strip_prefix("```").and_then(|r| r.split_once('\n')) else {
        return text;
    };
    if !matches!(first.trim(), "" | "jsx" | "tsx" | "mdx" | "html" | "svelte") {
        return text;
    }
    match rest.rfind("```") {
        // Closed before the end: a code block at the top of the page.
        Some(n) if !rest[n + 3..].trim().is_empty() => text,
        Some(n) => &rest[..n],
        None => rest,
    }
}

pub(crate) fn parse(text: &str, lib: &Library, final_: bool) -> Parsed {
    let src = unfence(text);
    let page = parse::parse(src);
    let low = lower::lower(&page, src, lib, final_);
    let mut found = Collector::new(lib, src, &[]);
    for f in low.found {
        found.add(Diagnostic {
            code: f.code,
            severity: f.severity,
            statement_id: f.id,
            text: clip(&src[f.span.0..f.span.1]),
            message: f.message,
            hint: f.hint,
        });
    }
    Parsed {
        stmts: low.stmts,
        diagnostics: found.finish(),
        incomplete: page.incomplete,
        limit: if low.too_large {
            Some("the page is too large, and part of it was left out")
        } else if page.too_deep {
            Some("the page nests too deeply, and the rest of it was left out")
        } else {
            None
        },
        blank: src.trim().is_empty(),
    }
}
