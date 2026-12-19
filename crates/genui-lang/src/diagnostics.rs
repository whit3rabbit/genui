//! What the parser dropped or cut. The grammar is lenient: a line that does not parse, text
//! after a complete expression and an unknown character all vanish without an OpenUI error, so
//! `(1 + 2)^3` shows 3. Small models write such lines often. The render stays as the spec
//! has it; this list lets the host refuse the page or ask for a repair (`repair.rs`).

use serde::Serialize;

use crate::lexer::{Tok, Token};
use crate::library::Library;
use crate::parser::{LostCall, Noted, RawStatement};

/// Most entries in one render. When there are more, the last entry says how many.
pub const MAX_DIAGNOSTICS: usize = 50;
/// Longest `text`, in characters.
pub const MAX_TEXT: usize = 120;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    /// `statement-dropped`, `trailing-tokens`, `skipped-character`, `lost-arguments`,
    /// `unsupported-syntax` and `unknown-prop` in a JSX page, or `limit-exceeded` for the
    /// entry that counts the ones left out.
    pub code: &'static str,
    /// `error` when a value is missing or wrong, `warning` when the page is as written.
    pub severity: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<String>,
    /// The source text concerned, cut to [`MAX_TEXT`] characters.
    pub text: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

pub(crate) fn clip(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(MAX_TEXT) {
        None => s.to_string(),
        Some(_) => s.chars().take(MAX_TEXT - 3).chain("...".chars()).collect(),
    }
}

pub(crate) struct Collector<'a> {
    lib: &'a Library,
    src: &'a str,
    skipped: &'a [usize],
    out: Vec<Diagnostic>,
    more: usize,
}

impl<'a> Collector<'a> {
    pub fn new(lib: &'a Library, src: &'a str, skipped: &'a [usize]) -> Self {
        Collector {
            lib,
            src,
            skipped,
            out: Vec::new(),
            more: 0,
        }
    }

    pub fn finish(mut self) -> Vec<Diagnostic> {
        if self.more > 0 {
            self.out.truncate(MAX_DIAGNOSTICS - 1);
            self.out.push(Diagnostic {
                code: "limit-exceeded",
                severity: "error",
                statement_id: None,
                text: String::new(),
                message: format!("{} more problems are not listed", self.more + 1),
                hint: None,
            });
        }
        self.out
    }

    /// Call once per statement, in order, with what the parser said about it.
    pub fn statement(&mut self, raw: &RawStatement, noted: &Noted) {
        let toks = &raw.tokens;
        let Ok((name, _)) = &noted.result else {
            // Nesting past the limit is already an error.
            if noted.result == Err(None) {
                self.dropped(raw, &noted.lost);
            }
            return;
        };
        // The last definition wins, so problems of an earlier one no longer matter.
        self.out
            .retain(|d| d.statement_id.as_deref() != Some(name.as_str()));

        for c in &noted.lost {
            let (from, to) = (toks[c.start].start, toks[c.end - 1].end);
            self.push(
                "lost-arguments",
                "error",
                name,
                &self.src[from..to],
                "this is not a function call, so its arguments are ignored".into(),
                Some(self.call_hint(toks, c)),
            );
        }

        let used_end = toks[noted.rest - 1].end;
        let rest = &toks[noted.rest..];
        // `x.map(...)` at the end of a statement is already reported above.
        if !rest.is_empty() && !noted.lost.iter().any(|c| c.paren == noted.rest) {
            let harmless = rest.iter().all(|t| t.tok == Tok::Comma);
            self.push(
                "trailing-tokens",
                if harmless { "warning" } else { "error" },
                name,
                &self.src[used_end..raw.end],
                format!(
                    "everything after `{}` is ignored",
                    clip(&self.src[toks[2].start..used_end])
                ),
                self.hint(rest, raw.start, raw.end),
            );
            if !harmless {
                // A skipped character is most likely why there was a rest: one entry is enough.
                return;
            }
        }

        let inside = self.skipped_in(raw.start, used_end);
        if !inside.is_empty() {
            self.skipped("error", name, raw, &inside);
        } else if rest.is_empty() {
            let line_end = self.src[raw.end..]
                .find('\n')
                .map_or(self.src.len(), |n| raw.end + n);
            let after = self.skipped_in(raw.end, line_end);
            if !after.is_empty() {
                self.skipped("warning", name, raw, &after);
            }
        }
    }

    fn skipped(&mut self, severity: &'static str, name: &str, raw: &RawStatement, chars: &[char]) {
        let mut list: Vec<String> = Vec::new();
        for c in chars.iter().map(|c| format!("`{c}`")) {
            if !list.contains(&c) && list.len() < 5 {
                list.push(c);
            }
        }
        let effect = if severity == "error" {
            ", which can change the value"
        } else {
            ""
        };
        self.push(
            "skipped-character",
            severity,
            name,
            &self.src[raw.start..raw.end],
            format!(
                "{} is not in the language and was skipped{effect}",
                list.join(", ")
            ),
            self.char_hint(chars),
        );
    }

    /// Reports a line that was meant as a statement. Prose around a program is dropped too,
    /// by design, so anything else stays silent.
    fn dropped(&mut self, raw: &RawStatement, lost: &[LostCall]) {
        let toks = &raw.tokens;
        let tok = |i: usize| toks.get(i).map(|t| &t.tok);
        let name = |i: usize| match tok(i) {
            Some(Tok::Ident(n) | Tok::Type(n) | Tok::State(n)) => Some(n.clone()),
            _ => None,
        };
        let is_eq = |i: usize| tok(i) == Some(&Tok::Eq);
        let keyword =
            matches!(tok(0), Some(Tok::Ident(k)) if matches!(k.as_str(), "const" | "let" | "var"));
        let bullet = matches!(tok(0), Some(Tok::Star | Tok::Minus));
        let (id, hint) = if name(0).is_some() && is_eq(1) {
            // `[Math.max(1, 2)]` fails on the comma, but the call is the mistake.
            let hint = self
                .hint(&toks[2..], raw.start, raw.end)
                .or_else(|| lost.last().map(|c| self.call_hint(toks, c)));
            (name(0), hint)
        } else if (keyword || bullet) && name(1).is_some() && is_eq(2) {
            let lead = if keyword {
                "`const`, `let` or `var`"
            } else {
                "a list marker"
            };
            (
                name(1),
                Some(format!("write `name = value`, without {lead}")),
            )
        } else if matches!(tok(0), Some(Tok::Type(_) | Tok::At(_)))
            && tok(1) == Some(&Tok::LParen)
            && toks[0].end == toks[1].start
        {
            (None, Some("give it a name: `name = ...`".into()))
        } else {
            return;
        };
        self.add(Diagnostic {
            code: "statement-dropped",
            severity: "error",
            statement_id: id,
            text: clip(&self.src[raw.start..raw.end]),
            message: "the statement does not parse and was left out".into(),
            hint,
        });
    }

    fn push(
        &mut self,
        code: &'static str,
        severity: &'static str,
        name: &str,
        text: &str,
        message: String,
        hint: Option<String>,
    ) {
        self.add(Diagnostic {
            code,
            severity,
            statement_id: Some(name.to_string()),
            text: clip(text),
            message,
            hint,
        });
    }

    pub fn add(&mut self, d: Diagnostic) {
        if self.out.len() < MAX_DIAGNOSTICS {
            self.out.push(d);
        } else {
            self.more += 1;
        }
    }

    /// Skipped characters in a byte range. `skipped` is sorted. A few are enough.
    fn skipped_in(&self, from: usize, to: usize) -> Vec<char> {
        let i = self.skipped.partition_point(|p| *p < from);
        self.skipped[i..]
            .iter()
            .take_while(|p| **p < to)
            .take(64)
            .filter_map(|p| self.src[*p..].chars().next())
            .collect()
    }

    fn power_hint(&self) -> String {
        if self.lib.functions.contains_key("Pow") {
            "there is no power operator: use `@Pow(base, exponent)`".into()
        } else {
            "there is no power operator: multiply, as in `x * x`".into()
        }
    }

    fn char_hint(&self, chars: &[char]) -> Option<String> {
        chars.iter().find_map(|c| match c {
            '^' => Some(self.power_hint()),
            '`' => Some("there are no template strings: join text with `+`".into()),
            '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}' => {
                Some("write text in straight quotes: \"...\"".into())
            }
            _ => None,
        })
    }

    /// Names the JavaScript habit behind the tokens that did not parse.
    fn hint(&self, toks: &[Token], from: usize, to: usize) -> Option<String> {
        toks.windows(2)
            .filter(|w| w[0].end == w[1].start)
            .find_map(|w| match (&w[0].tok, &w[1].tok) {
                (Tok::Star, Tok::Star) => Some(self.power_hint()),
                (Tok::EqEq, Tok::Eq) => Some("write `==`, not `===`".into()),
                (Tok::NotEq, Tok::Eq) => Some("write `!=`, not `!==`".into()),
                (Tok::Eq, Tok::Gt) => Some(
                    "you cannot define functions: use `@Each(list, \"item\", ...)` or \
                     `@Filter(list, \"field\", \"==\", value)`"
                        .into(),
                ),
                (Tok::Dot, Tok::Dot) => Some("there is no `...` spread".into()),
                _ => None,
            })
            .or_else(|| self.char_hint(&self.skipped_in(from, to)))
    }

    fn call_hint(&self, toks: &[Token], c: &LostCall) -> String {
        let name = match &toks[c.paren - 1].tok {
            Tok::Ident(n) | Tok::Type(n) => n.as_str(),
            _ => "",
        };
        let usage = match name.to_ascii_lowercase().as_str() {
            "map" | "foreach" | "each" => "use `@Each(list, \"item\", ...)`".into(),
            "filter" => "use `@Filter(list, \"field\", \"==\", value)`".into(),
            "tofixed" | "round" => "use `@Round(value, decimals)`".into(),
            "pow" => self.power_hint(),
            lower => self
                .lib
                .functions
                .keys()
                .map(String::as_str)
                .chain(crate::parser::BUILTIN_FUNCTIONS.iter().copied())
                .find(|f| f.eq_ignore_ascii_case(lower))
                .map_or_else(String::new, |f| format!("use `@{f}(...)`")),
        };
        if usage.is_empty() {
            "only `@Name(...)` calls a function".into()
        } else {
            format!("only `@Name(...)` calls a function: {usage}")
        }
    }
}
