//! Validation rules for input components (section 5.4).

use serde_json::Value as Json;

use crate::number::{is_js_whitespace, string_to_number};
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Validation {
    Valid,
    /// The first failing rule.
    Invalid(String),
    /// A `pattern` this crate cannot check with ECMAScript's meaning: features outside
    /// section 5.4's common set, a pattern too large to compile, or text with characters
    /// beyond U+FFFF. Hosts must not treat this as valid.
    Unchecked(String),
}

/// Check `value` against a rules object, rules in key order.
pub fn validate(value: &Value, rules: &Json) -> Validation {
    let Some(rules) = rules.as_object() else {
        return Validation::Valid;
    };
    let empty = match value {
        Value::Null | Value::Dropped => true,
        Value::Str(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    };
    for (rule, arg) in rules {
        let on = |a: &Json| !matches!(a, Json::Bool(false) | Json::Null);
        if rule == "required" {
            if on(arg) && empty {
                return Validation::Invalid(rule.clone());
            }
            continue;
        }
        if empty {
            continue;
        }
        let ok = match rule.as_str() {
            "email" => !on(arg) || matches!(value, Value::Str(s) if is_email(s)),
            "url" => !on(arg) || matches!(value, Value::Str(s) if is_url(s)),
            "numeric" => !on(arg) || is_numeric(value),
            "minLength" | "maxLength" => {
                let Some(n) = arg.as_f64() else { continue };
                let len = match value {
                    Value::Str(s) => s.encode_utf16().count() as f64,
                    Value::Array(a) => a.len() as f64,
                    _ => continue,
                };
                if rule == "minLength" {
                    len >= n
                } else {
                    len <= n
                }
            }
            "min" | "max" => {
                let Some(n) = arg.as_f64() else { continue };
                let v = value.to_number();
                if rule == "min" {
                    v >= n
                } else {
                    v <= n
                }
            }
            "pattern" => {
                let Some(p) = arg.as_str() else { continue };
                match pattern_matches(p, value) {
                    Some(ok) => ok,
                    None => return Validation::Unchecked(rule.clone()),
                }
            }
            _ => true,
        };
        if !ok {
            return Validation::Invalid(rule.clone());
        }
    }
    Validation::Valid
}

/// `^[^\s@]+@[^\s@]+\.[^\s@]+$`
fn is_email(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = s.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && domain
            .char_indices()
            .any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
}

/// An absolute URL with a scheme and a host.
fn is_url(s: &str) -> bool {
    if s.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    let mut sc = scheme.chars();
    let scheme_ok = sc.next().is_some_and(|c| c.is_ascii_alphabetic())
        && sc.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    let Some(after) = rest.strip_prefix("//") else {
        return false;
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    scheme_ok && !host.is_empty()
}

/// A number that is not NaN, or a non-blank string whose `parseFloat` is not NaN.
fn is_numeric(v: &Value) -> bool {
    match v {
        Value::Num(n) => !n.is_nan(),
        Value::Str(s) => !s.trim().is_empty() && parse_float_ok(s),
        _ => false,
    }
}

/// Whether ECMAScript `parseFloat` finds a number at the start of `s`.
fn parse_float_ok(s: &str) -> bool {
    let t = s.trim_start_matches(is_js_whitespace);
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    if t.starts_with("Infinity") {
        return true;
    }
    let digits_then = |x: &str| x.chars().next().is_some_and(|c| c.is_ascii_digit());
    digits_then(t)
        || (t.starts_with('.') && digits_then(&t[1..]))
        || !string_to_number(t).is_nan() && !t.is_empty()
}

/// Patterns longer than this stay unchecked.
const MAX_PATTERN_LEN: usize = 1024;
/// Compiled size cap in bytes (`regex` defaults to 10 MiB; a field rule needs far less).
const MAX_PATTERN_PROGRAM: usize = 1 << 20;

/// ECMAScript `\s` (WhiteSpace and LineTerminator), as class contents. Unicode `\s` in
/// `regex` also holds U+0085, which ECMAScript does not.
const JS_SPACE: &str =
    r"\t\n\x0B\x0C\r \xA0\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";
const JS_DIGIT: &str = "0-9";
const JS_WORD: &str = "0-9A-Za-z_";

/// `new RegExp(pattern).test(String(value))`, or `None` when the answer might differ from
/// ECMAScript's. Matching is linear time.
fn pattern_matches(pattern: &str, value: &Value) -> Option<bool> {
    let subject = match value {
        Value::Str(s) => s.clone(),
        Value::Num(_) | Value::Bool(_) => value.to_js_string(),
        _ => return None,
    };
    // Without the `u` flag ECMAScript matches UTF-16 code units: a character beyond U+FFFF
    // is two of them to `.`, classes and quantifiers.
    let astral = |s: &str| s.chars().any(|c| c as u32 > 0xFFFF);
    if pattern.len() > MAX_PATTERN_LEN || astral(pattern) || astral(&subject) {
        return None;
    }
    let translated = js_pattern_to_rust(pattern)?;
    let re = regex::RegexBuilder::new(&translated)
        .size_limit(MAX_PATTERN_PROGRAM)
        .dfa_size_limit(MAX_PATTERN_PROGRAM)
        .nest_limit(64)
        .build()
        .ok()?;
    Some(re.is_match(&subject))
}

/// An ECMAScript pattern (no flags) in `regex` syntax with the same meaning, or `None` where
/// the two could differ. Section 5.4 needs only classes, quantifiers, anchors, groups and
/// alternation; escapes that mean something else in `regex` (`\p`, `\z`, `\<`, digits) and
/// lookaround are refused, never guessed.
fn js_pattern_to_rust(p: &str) -> Option<String> {
    let chars: Vec<char> = p.chars().collect();
    let mut out = String::with_capacity(p.len() * 2);
    let mut i = 0;
    let mut in_class = false;
    // 0: after an atom, 1: after a quantifier, 2: after a lazy `?`. ECMAScript rejects a
    // quantifier on a quantifier ("nothing to repeat"); `regex` accepts `a**`.
    let mut quant = 0u8;
    let hex = |from: usize, n: usize| -> Option<String> {
        let h: String = chars.get(from..from + n)?.iter().collect();
        h.chars().all(|c| c.is_ascii_hexdigit()).then_some(h)
    };
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if !in_class {
            let is_quant = matches!(c, '*' | '+' | '?')
                || (c == '{'
                    && quantifier_len(&chars[i..].iter().take(24).collect::<String>()).is_some());
            quant = match (is_quant, c, quant) {
                (false, ..) => 0,
                (true, '?', 1) => 2,
                (true, _, 0) => 1,
                (true, ..) => return None,
            };
        }
        if c == '\\' {
            let e = *chars.get(i)?;
            i += 1;
            match (e, in_class) {
                ('d', false) => out.push_str(&format!("[{JS_DIGIT}]")),
                ('D', false) => out.push_str(&format!("[^{JS_DIGIT}]")),
                ('w', false) => out.push_str(&format!("[{JS_WORD}]")),
                ('W', false) => out.push_str(&format!("[^{JS_WORD}]")),
                ('s', false) => out.push_str(&format!("[{JS_SPACE}]")),
                ('S', false) => out.push_str(&format!("[^{JS_SPACE}]")),
                // ASCII word boundaries, as in ECMAScript.
                ('b', false) => out.push_str(r"(?-u:\b)"),
                ('B', false) => out.push_str(r"(?-u:\B)"),
                ('d', true) => out.push_str(JS_DIGIT),
                ('w', true) => out.push_str(JS_WORD),
                ('s', true) => out.push_str(JS_SPACE),
                // Backspace inside a class.
                ('b', true) => out.push_str(r"\x08"),
                ('n' | 'r' | 't' | 'v' | 'f', _) => {
                    out.push('\\');
                    out.push(e);
                }
                ('x', _) => {
                    out.push_str(&format!(r"\x{{{}}}", hex(i, 2)?));
                    i += 2;
                }
                ('u', _) => {
                    out.push_str(&format!(r"\x{{{}}}", hex(i, 4)?));
                    i += 4;
                }
                // Negated shorthands in a class, backreferences, `\0`, `\c`, `\p`, and
                // letters that are plain in ECMAScript but features in `regex`.
                (e, _) if e.is_ascii_alphanumeric() => return None,
                (e, _) => push_literal(&mut out, e),
            }
            continue;
        }
        if in_class {
            match c {
                ']' => {
                    in_class = false;
                    out.push(']');
                }
                // Class set operators and nested classes in `regex`, literals in ECMAScript.
                '[' | '&' | '~' => push_literal(&mut out, c),
                '-' if chars.get(i) == Some(&'-') => return None,
                _ => out.push(c),
            }
            continue;
        }
        match c {
            '[' => {
                in_class = true;
                out.push('[');
                if chars.get(i) == Some(&'^') {
                    out.push('^');
                    i += 1;
                }
                // `[]` matches nothing and `[^]` anything in ECMAScript; `regex` reads a
                // literal `]` there.
                if chars.get(i) == Some(&']') {
                    return None;
                }
            }
            '.' => out.push_str(r"[^\n\r\x{2028}\x{2029}]"),
            '(' if chars.get(i) == Some(&'?') => {
                // Only non-capturing and named groups; lookaround is refused.
                let rest: String = chars[i..].iter().take(MAX_PATTERN_LEN).collect();
                if rest.starts_with("?:") {
                    out.push_str("(?:");
                    i += 2;
                } else {
                    // Named groups only; `(?<=`, `(?<!` and anything else is refused.
                    let name = rest
                        .strip_prefix("?<")
                        .and_then(|r| r.split_once('>'))
                        .map(|(n, _)| n.to_string())
                        .filter(|n| {
                            n.chars()
                                .next()
                                .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
                                && n.chars().all(|x| x.is_ascii_alphanumeric() || x == '_')
                        })?;
                    // ASCII only, so the byte length is the character count.
                    out.push_str(&format!("(?<{name}>"));
                    i += 2 + name.len() + 1;
                }
            }
            '{' => {
                // A quantifier `{n}`, `{n,}`, `{n,m}`; any other brace is a literal in
                // ECMAScript (Annex B).
                let rest: String = chars[i..].iter().take(24).collect();
                match quantifier_len(&rest) {
                    Some(n) => {
                        out.push('{');
                        out.push_str(&rest[..n]);
                        i += n;
                    }
                    None => push_literal(&mut out, '{'),
                }
            }
            '}' | ']' => push_literal(&mut out, c),
            _ => out.push(c),
        }
    }
    (!in_class).then_some(out)
}

/// Length of `n}`, `n,}` or `n,m}` at the start of `s` (after the opening brace).
fn quantifier_len(s: &str) -> Option<usize> {
    let digits = |t: &str| t.chars().take_while(char::is_ascii_digit).count();
    let a = digits(s);
    if a == 0 {
        return None;
    }
    let mut n = a;
    if s[n..].starts_with(',') {
        n += 1 + digits(&s[n + 1..]);
    }
    s[n..].starts_with('}').then_some(n + 1)
}

fn push_literal(out: &mut String, c: char) {
    out.push_str(&format!(r"\x{{{:X}}}", c as u32));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, s: &str) -> Option<bool> {
        pattern_matches(p, &Value::Str(s.into()))
    }

    #[test]
    fn ascii_shorthands_follow_ecmascript() {
        // Arabic-Indic digit and accented letter: Unicode in `regex`, not in ECMAScript.
        assert_eq!(m(r"^\d$", "\u{0663}"), Some(false));
        assert_eq!(m(r"^\w+$", "café"), Some(false));
        assert_eq!(m(r"^\W$", "é"), Some(true));
        assert_eq!(m(r"\bcat\b", "a cat."), Some(true));
        assert_eq!(m(r"^[\d-]+$", "12-3"), Some(true));
        assert_eq!(m(r"^[A-Z]{2}\d{3}$", "AB123"), Some(true));
        assert_eq!(m(r"^[A-Z]{2}\d{3}$", "ab123"), Some(false));
    }

    #[test]
    fn js_space_class_agrees_with_is_js_whitespace() {
        let re = |p: &str| regex::Regex::new(&js_pattern_to_rust(p).unwrap()).unwrap();
        let (space, not_space) = (re(r"^\s$"), re(r"^\S$"));
        for cp in 0u32..=0xFFFF {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            let s = c.to_string();
            assert_eq!(space.is_match(&s), is_js_whitespace(c), "U+{cp:04X}");
            assert_eq!(not_space.is_match(&s), !is_js_whitespace(c), "U+{cp:04X}");
        }
    }

    #[test]
    fn dot_stops_at_js_line_terminators() {
        for t in ["\n", "\r", "\u{2028}", "\u{2029}"] {
            assert_eq!(m("^.$", t), Some(false));
        }
        assert_eq!(m("^.$", "\u{0085}"), Some(true));
    }

    #[test]
    fn braces_and_brackets_that_are_literal_in_ecmascript() {
        assert_eq!(m("^a{$", "a{"), Some(true));
        assert_eq!(m("^a{x}$", "a{x}"), Some(true));
        assert_eq!(m("^}$", "}"), Some(true));
        assert_eq!(m("^[a&&b]$", "&"), Some(true));
        assert_eq!(m("^[[]$", "["), Some(true));
        assert_eq!(m(r"^\.\/$", "./"), Some(true));
        // A word boundary in `regex`, a literal `<` in ECMAScript.
        assert_eq!(m(r"^\<$", "<"), Some(true));
        assert_eq!(m(r"^\x41\u0042$", "AB"), Some(true));
        assert_eq!(m("^(?:ab|cd)+(?<tail>x)?$", "abcdx"), Some(true));
        assert_eq!(m("^a+?b{1,2}?$", "aab"), Some(true));
    }

    #[test]
    fn anything_that_could_differ_is_unchecked() {
        for p in [
            r"(a)\1", r"(?=a)", r"(?<=a)b", r"(?!a)", r"\p{L}", r"\z", r"\0", r"\cA", "[]", "[^]",
            "[a", "(?i)a", r"[\D]", r"\u{41}", r"\x4", "a**", "a???", "a{2}*", "[a--b]",
        ] {
            assert_eq!(m(p, "a"), None, "{p}");
        }
        assert_eq!(m("^.$", "\u{1F600}"), None);
        assert_eq!(m(&"a".repeat(MAX_PATTERN_LEN + 1), "a"), None);
        // Compiles past the size limit.
        assert_eq!(m("(?:a{1000}){1000}", "a"), None);
    }

    #[test]
    fn non_string_values() {
        assert_eq!(pattern_matches(r"^\d+$", &Value::Num(42.0)), Some(true));
        assert_eq!(pattern_matches("^true$", &Value::Bool(true)), Some(true));
        assert_eq!(pattern_matches("a", &Value::Array(vec![])), None);
    }

    #[test]
    fn validate_reports_pattern() {
        let rules = serde_json::json!({"pattern": "^[a-z]+$"});
        assert_eq!(
            validate(&Value::Str("abc".into()), &rules),
            Validation::Valid
        );
        assert_eq!(
            validate(&Value::Str("ABC".into()), &rules),
            Validation::Invalid("pattern".into())
        );
        assert_eq!(
            validate(
                &Value::Str("a".into()),
                &serde_json::json!({"pattern": "(?=a)"})
            ),
            Validation::Unchecked("pattern".into())
        );
    }
}
