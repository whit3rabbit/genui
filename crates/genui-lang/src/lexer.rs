//! Spec section 1.3. Lexing never fails: a character that matches no rule is skipped.

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Newline,
    LParen,
    RParen,
    LBrack,
    RBrack,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Eq,
    True,
    False,
    Null,
    Str(String),
    Num(f64),
    /// Lowercase or `_` first letter: a reference.
    Ident(String),
    /// Uppercase first letter: a component name when it heads a call.
    Type(String),
    /// `$name`, with the `$`.
    State(String),
    /// `@name`, without the `@`.
    At(String),
    Dot,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
    Not,
    Question,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    /// The text ended inside a string (it was closed implicitly).
    pub unterminated_string: bool,
    /// Byte offsets of skipped characters, for diagnostics. White space and `;` are left
    /// out: skipping them cannot change a value.
    pub skipped: Vec<usize>,
}

pub fn lex(src: &str) -> Lexed {
    let b = src.as_bytes();
    let mut out = Lexed::default();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let simple = match c {
            b'\n' => Some(Tok::Newline),
            b'(' => Some(Tok::LParen),
            b')' => Some(Tok::RParen),
            b'[' => Some(Tok::LBrack),
            b']' => Some(Tok::RBrack),
            b'{' => Some(Tok::LBrace),
            b'}' => Some(Tok::RBrace),
            b',' => Some(Tok::Comma),
            b':' => Some(Tok::Colon),
            b'.' if !b.get(i + 1).is_some_and(u8::is_ascii_digit) || prev_is_value(&out.tokens) => {
                Some(Tok::Dot)
            }
            b'+' => Some(Tok::Plus),
            b'*' => Some(Tok::Star),
            b'/' => Some(Tok::Slash),
            b'%' => Some(Tok::Percent),
            b'?' => Some(Tok::Question),
            _ => None,
        };
        if let Some(tok) = simple {
            i += 1;
            out.tokens.push(Token { tok, start, end: i });
            continue;
        }
        match c {
            b' ' | b'\t' | b'\r' => i += 1,
            b'=' | b'!' | b'>' | b'<' => {
                let eq = b.get(i + 1) == Some(&b'=');
                let tok = match (c, eq) {
                    (b'=', true) => Tok::EqEq,
                    (b'=', false) => Tok::Eq,
                    (b'!', true) => Tok::NotEq,
                    (b'!', false) => Tok::Not,
                    (b'>', true) => Tok::Ge,
                    (b'>', false) => Tok::Gt,
                    (b'<', true) => Tok::Le,
                    _ => Tok::Lt,
                };
                i += if eq { 2 } else { 1 };
                out.tokens.push(Token { tok, start, end: i });
            }
            // A single `&` or `|` means `&&` or `||`.
            b'&' | b'|' => {
                i += if b.get(i + 1) == Some(&c) { 2 } else { 1 };
                let tok = if c == b'&' { Tok::And } else { Tok::Or };
                out.tokens.push(Token { tok, start, end: i });
            }
            b'-' => {
                let digit_follows = b.get(i + 1).is_some_and(u8::is_ascii_digit);
                if digit_follows && !prev_is_value(&out.tokens) {
                    let (v, end) = number(b, i + 1);
                    i = end;
                    out.tokens.push(Token {
                        tok: Tok::Num(-v),
                        start,
                        end: i,
                    });
                } else {
                    i += 1;
                    out.tokens.push(Token {
                        tok: Tok::Minus,
                        start,
                        end: i,
                    });
                }
            }
            b'0'..=b'9' => {
                let (v, end) = number(b, i);
                i = end;
                out.tokens.push(Token {
                    tok: Tok::Num(v),
                    start,
                    end: i,
                });
            }
            // A `.` followed by a digit after a non-value, as in `.5`: not in the grammar.
            // Skip it like any other unmatched character.
            b'.' => {
                out.skipped.push(i);
                i += 1;
            }
            b'"' | b'\'' => {
                let (s, end, closed) = string(src, i);
                if !closed {
                    out.unterminated_string = true;
                }
                i = end;
                out.tokens.push(Token {
                    tok: Tok::Str(s),
                    start,
                    end: i,
                });
            }
            b'$' | b'@' => {
                let end = ident_end(b, i + 1);
                if end == i + 1 {
                    out.skipped.push(i);
                    i += 1; // a lone `$` or `@` matches no rule
                    continue;
                }
                let name = &src[i + 1..end];
                let tok = if c == b'$' {
                    Tok::State(format!("${name}"))
                } else {
                    Tok::At(name.to_string())
                };
                i = end;
                out.tokens.push(Token { tok, start, end: i });
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let end = ident_end(b, i);
                let word = &src[i..end];
                let tok = match word {
                    "true" => Tok::True,
                    "false" => Tok::False,
                    "null" => Tok::Null,
                    _ if c.is_ascii_uppercase() => Tok::Type(word.to_string()),
                    _ => Tok::Ident(word.to_string()),
                };
                i = end;
                out.tokens.push(Token { tok, start, end: i });
            }
            _ => {
                // Skip one whole UTF-8 character.
                let ch = src[i..].chars().next().unwrap_or(' ');
                if !(ch == ';' || ch.is_whitespace() || matches!(ch, '\u{200b}' | '\u{feff}')) {
                    out.skipped.push(i);
                }
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// A `-` is subtraction after a value: a literal, reference, call, `)` or `]`, but not `}`.
fn prev_is_value(tokens: &[Token]) -> bool {
    matches!(
        tokens.last().map(|t| &t.tok),
        Some(
            Tok::Str(_)
                | Tok::Num(_)
                | Tok::True
                | Tok::False
                | Tok::Null
                | Tok::Ident(_)
                | Tok::Type(_)
                | Tok::State(_)
                | Tok::RParen
                | Tok::RBrack
        )
    )
}

fn ident_end(b: &[u8], mut i: usize) -> usize {
    if i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
        i += 1;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
    }
    i
}

/// `[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?`. An `e` is always an exponent marker, even with no
/// digits after it; the value of such a number is implementation-defined, here the mantissa.
fn number(b: &[u8], mut i: usize) -> (f64, usize) {
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    let mantissa_end = i;
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let digits = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i > digits {
            let text = std::str::from_utf8(&b[start..i]).unwrap_or("0");
            return (text.parse().unwrap_or(0.0), i);
        }
    }
    let text = std::str::from_utf8(&b[start..mantissa_end]).unwrap_or("0");
    (text.parse().unwrap_or(0.0), i)
}

/// Returns the decoded string, the end offset, and whether it was closed.
fn string(src: &str, start: usize) -> (String, usize, bool) {
    let quote = src.as_bytes()[start] as char;
    let mut out = String::new();
    let mut it = src[start + 1..].char_indices();
    let base = start + 1;
    while let Some((off, c)) = it.next() {
        if c == quote {
            return (out, base + off + 1, true);
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some((_, e)) = it.next() else {
            // Ends mid-escape: the backslash is kept (section 4, rule 2).
            out.push('\\');
            return (out, src.len(), false);
        };
        match (quote, e) {
            (_, '\\') => out.push('\\'),
            (_, 'n') => out.push('\n'),
            (_, 't') => out.push('\t'),
            ('\'', '\'') => out.push('\''),
            ('"', '"') => out.push('"'),
            ('"', '/') => out.push('/'),
            ('"', 'b') => out.push('\u{8}'),
            ('"', 'f') => out.push('\u{c}'),
            ('"', 'r') => out.push('\r'),
            ('"', 'u') => {
                let rest = &src[base + off + 2..];
                let hex: String = rest.chars().take(4).collect();
                match (hex.len() == 4)
                    .then(|| u32::from_str_radix(&hex, 16).ok())
                    .flatten()
                {
                    Some(cp) => {
                        out.push(decode_utf16_unit(cp, rest, &mut it));
                        for _ in 0..4 {
                            it.next();
                        }
                    }
                    // A partly received escape is implementation-defined: kept as written.
                    None => {
                        out.push('\\');
                        out.push('u');
                    }
                }
            }
            // Any other escaped character is kept as is.
            (_, other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    (out, src.len(), false)
}

/// A lone surrogate becomes U+FFFD; a valid pair `😀` is joined.
fn decode_utf16_unit(cp: u32, rest: &str, it: &mut std::str::CharIndices<'_>) -> char {
    if (0xD800..0xDC00).contains(&cp) {
        let tail = rest.get(4..10).unwrap_or("");
        if let Some(lo_hex) = tail.strip_prefix("\\u") {
            if let Ok(lo) = u32::from_str_radix(lo_hex, 16) {
                if (0xDC00..0xE000).contains(&lo) {
                    for _ in 0..6 {
                        it.next();
                    }
                    let joined = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                    return char::from_u32(joined).unwrap_or('\u{FFFD}');
                }
            }
        }
    }
    char::from_u32(cp).unwrap_or('\u{FFFD}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex(s).tokens.into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn minus_after_value_is_subtraction() {
        assert_eq!(toks("1 -2"), vec![Tok::Num(1.0), Tok::Minus, Tok::Num(2.0)]);
        assert_eq!(toks(", -2"), vec![Tok::Comma, Tok::Num(-2.0)]);
        assert_eq!(toks("} -2"), vec![Tok::RBrace, Tok::Num(-2.0)]);
    }

    #[test]
    fn digit_field_and_trailing_dot() {
        assert_eq!(
            toks("m.0.1"),
            vec![Tok::Ident("m".into()), Tok::Dot, Tok::Num(0.1)]
        );
        assert_eq!(toks("1."), vec![Tok::Num(1.0), Tok::Dot]);
    }

    #[test]
    fn unterminated_string_keeps_trailing_backslash() {
        let l = lex("\"a\\");
        assert!(l.unterminated_string);
        assert_eq!(l.tokens[0].tok, Tok::Str("a\\".into()));
    }

    #[test]
    fn skips_unknown_characters() {
        assert_eq!(
            toks("a;b"),
            vec![Tok::Ident("a".into()), Tok::Ident("b".into())]
        );
    }
}
