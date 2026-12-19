//! Statement boundaries (section 1.4) and the expression grammar (sections 1.5, 1.6).

use crate::lexer::{Tok, Token};
use crate::number::number_to_string;

/// Nesting limit for expressions. Deeper input fails to parse instead of overflowing the stack.
pub const MAX_DEPTH: usize = 96;
/// Height limit for the tree, which `a + 1 + 1 ...` and `a.b.c ...` grow without nesting: each
/// operator goes on top of the last, and every later walk (even freeing it) recurses.
/// Evaluation stops at 128 levels, so nothing past this would show a value.
pub(crate) const MAX_HEIGHT: usize = 512;

/// Names that are built-in functions or actions. `Count(x)` without `@` is the reference
/// `Count`, with its arguments lost (section 1.5).
pub const BUILTIN_FUNCTIONS: &[&str] = &[
    "Count", "First", "Last", "Sum", "Avg", "Min", "Max", "Filter", "Sort", "Round", "Abs",
    "Floor", "Ceil", "Each",
];
pub const BUILTIN_ACTIONS: &[&str] = &["Set", "Reset", "Run", "ToAssistant", "OpenUrl"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    /// A bare name: a statement or an `@Each` loop variable.
    Ref(String),
    /// `$name`, with the `$`.
    State(String),
    /// `$name = expr` inside an expression (two-way binding).
    Assign(String, Box<Expr>),
    /// A component call. Unknown names are kept so validation can report them.
    Comp(String, Vec<Expr>),
    /// `@Name(args)`: a built-in, an action, or a library function or action.
    Call(String, Vec<Expr>),
    /// `Action([...])` or `@Action([...])`.
    Actions(Vec<Expr>),
    Query(Vec<Expr>),
    Mutation(Vec<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    /// What a JSX page can say and OpenUI Lang cannot (`jsx.rs`). This parser never makes one.
    Js(crate::jsx::JsOp, Vec<Expr>),
}

/// One statement as found in the token stream.
#[derive(Debug, Clone)]
pub struct RawStatement {
    pub tokens: Vec<Token>,
    pub start: usize,
    pub end: usize,
    /// The ending newline arrived and nothing can extend it (section 4, rule 1).
    pub completed: bool,
    /// The statement ended inside a string or an open bracket and was closed implicitly.
    pub needed_closing: bool,
}

/// Split tokens into statements. With `final_` the stream has ended, so the tail is
/// finalized (section 4, rule 7).
pub fn split(tokens: &[Token], unterminated_string: bool, final_: bool) -> Vec<RawStatement> {
    let mut out = Vec::new();
    let mut cur: Vec<Token> = Vec::new();
    let mut stack: Vec<Tok> = Vec::new();
    let mut open_q = 0usize; // `?` without its `:` yet
    let mut awaiting_operand = false; // after a ternary's `:`, before its operand

    let flush = |cur: &mut Vec<Token>, out: &mut Vec<RawStatement>, completed: bool, closing| {
        if cur.is_empty() {
            return;
        }
        let start = cur[0].start;
        let end = cur.last().map_or(start, |t| t.end);
        out.push(RawStatement {
            tokens: std::mem::take(cur),
            start,
            end,
            completed,
            needed_closing: closing,
        });
    };

    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        match &t.tok {
            Tok::Newline if stack.is_empty() => {
                if cur.is_empty() {
                    i += 1;
                    continue;
                }
                if open_q > 0 || awaiting_operand {
                    i += 1;
                    continue;
                }
                // Rule 3: the next line's first token decides; while streaming, a boundary
                // waits until that token has arrived.
                match tokens[i + 1..].iter().find(|t| t.tok != Tok::Newline) {
                    Some(n) if n.tok == Tok::Question => {
                        i += 1;
                        continue;
                    }
                    Some(_) => flush(&mut cur, &mut out, true, false),
                    None if final_ => flush(&mut cur, &mut out, true, false),
                    None => {
                        // Also wait when the very next line is blank so far.
                        flush(&mut cur, &mut out, false, false);
                    }
                }
                i += 1;
                continue;
            }
            Tok::Newline => {
                i += 1;
                continue;
            }
            Tok::LParen | Tok::LBrack | Tok::LBrace => {
                stack.push(t.tok.clone());
            }
            Tok::RParen | Tok::RBrack | Tok::RBrace => {
                let opener = match t.tok {
                    Tok::RParen => Tok::LParen,
                    Tok::RBrack => Tok::LBrack,
                    _ => Tok::LBrace,
                };
                if stack.last() != Some(&opener) {
                    // A closing bracket that does not match is skipped.
                    i += 1;
                    continue;
                }
                stack.pop();
                if stack.is_empty() {
                    awaiting_operand = false;
                }
            }
            Tok::Question if stack.is_empty() => {
                open_q += 1;
                awaiting_operand = false;
            }
            Tok::Colon if stack.is_empty() && open_q > 0 => {
                open_q -= 1;
                awaiting_operand = true;
            }
            tok if stack.is_empty() && is_operand_token(tok) => {
                awaiting_operand = false;
            }
            _ => {}
        }
        cur.push(t.clone());
        i += 1;
    }
    let closing = !stack.is_empty() || unterminated_string;
    flush(&mut cur, &mut out, final_, closing);
    out
}

fn is_operand_token(t: &Tok) -> bool {
    matches!(
        t,
        Tok::Str(_)
            | Tok::Num(_)
            | Tok::True
            | Tok::False
            | Tok::Null
            | Tok::Ident(_)
            | Tok::Type(_)
            | Tok::State(_)
    )
}

/// A statement's name and right side. `None` when the line is not `name = expression` or the
/// expression does not parse.
pub fn parse_statement(raw: &RawStatement) -> Option<(String, Expr)> {
    parse_statement_checked(raw).ok()
}

/// As [`parse_statement`], telling a statement dropped for nesting past [`MAX_DEPTH`]
/// (`Err(Some(name))`) apart from one that does not parse (`Err(None)`), so the first can
/// be reported instead of vanishing.
pub fn parse_statement_checked(raw: &RawStatement) -> Result<(String, Expr), Option<String>> {
    parse_statement_noted(raw).result
}

/// A parsed statement, plus what the grammar made the parser ignore (`diagnostics.rs`).
pub(crate) struct Noted {
    pub result: Result<(String, Expr), Option<String>>,
    /// Calls the grammar does not have, as in `foo(x)` or `a.b(x)`: their arguments are lost.
    pub lost: Vec<LostCall>,
    /// Index in `RawStatement::tokens` of the first token after the expression.
    pub rest: usize,
}

/// Indices in `RawStatement::tokens`.
pub(crate) struct LostCall {
    pub start: usize,
    pub paren: usize,
    /// One past the closing bracket.
    pub end: usize,
}

/// Past this many, more entries could not be shown (`diagnostics::MAX_DIAGNOSTICS`).
const MAX_LOST: usize = 64;

pub(crate) fn parse_statement_noted(raw: &RawStatement) -> Noted {
    let toks = &raw.tokens;
    let name = match toks.first().map(|t| &t.tok) {
        Some(Tok::Ident(n)) | Some(Tok::Type(n)) | Some(Tok::State(n)) => Some(n.clone()),
        _ => None,
    };
    let (Some(name), Some(Tok::Eq)) = (name, toks.get(1).map(|t| &t.tok)) else {
        return Noted {
            result: Err(None),
            lost: Vec::new(),
            rest: 0,
        };
    };
    let mut p = Parser {
        toks,
        pos: 2,
        depth: 0,
        height: 0,
        too_deep: false,
        lost: Vec::new(),
    };
    let result = match p.expr() {
        // Trailing tokens after a complete expression are implementation-defined: ignored,
        // and reported as a diagnostic.
        Some(expr) => Ok((name, expr)),
        None if p.too_deep => Err(Some(name)),
        None => Err(None),
    };
    Noted {
        result,
        rest: p.pos.min(toks.len()),
        lost: p.lost,
    }
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    depth: usize,
    /// At least the height of the tree built so far by the innermost `expr`.
    height: usize,
    /// The parse failed because of `MAX_DEPTH` or `MAX_HEIGHT`, not a syntax error.
    too_deep: bool,
    lost: Vec<LostCall>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }

    fn bump(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).map(|t| t.tok.clone());
        self.pos += 1;
        t
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == Some(t) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// A closing bracket, or the end of input (implicit closing).
    fn close(&mut self, t: &Tok) -> bool {
        self.eat(t) || self.peek().is_none()
    }

    fn expr(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.too_deep = true;
            return None;
        }
        let outside = std::mem::replace(&mut self.height, 0);
        let e = self.ternary();
        self.height = outside.max(self.height + 1);
        self.depth -= 1;
        e
    }

    /// One more node on top of the tree. `None` when that makes it too tall.
    fn grow(&mut self) -> Option<()> {
        self.height += 1;
        self.too_deep |= self.height > MAX_HEIGHT;
        (!self.too_deep).then_some(())
    }

    fn ternary(&mut self) -> Option<Expr> {
        let cond = self.binary(0)?;
        if !self.eat(&Tok::Question) {
            return Some(cond);
        }
        let then = self.expr()?;
        if !self.eat(&Tok::Colon) {
            return None;
        }
        let other = self.expr()?;
        Some(Expr::Ternary(
            Box::new(cond),
            Box::new(then),
            Box::new(other),
        ))
    }

    /// Precedence climbing over levels 2..7 of section 1.5.
    fn binary(&mut self, level: usize) -> Option<Expr> {
        const LEVELS: usize = 6;
        if level == LEVELS {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        loop {
            let op = match (level, self.peek()) {
                (0, Some(Tok::Or)) => BinOp::Or,
                (1, Some(Tok::And)) => BinOp::And,
                (2, Some(Tok::EqEq)) => BinOp::Eq,
                (2, Some(Tok::NotEq)) => BinOp::Ne,
                (3, Some(Tok::Gt)) => BinOp::Gt,
                (3, Some(Tok::Lt)) => BinOp::Lt,
                (3, Some(Tok::Ge)) => BinOp::Ge,
                (3, Some(Tok::Le)) => BinOp::Le,
                (4, Some(Tok::Plus)) => BinOp::Add,
                (4, Some(Tok::Minus)) => BinOp::Sub,
                (5, Some(Tok::Star)) => BinOp::Mul,
                (5, Some(Tok::Slash)) => BinOp::Div,
                (5, Some(Tok::Percent)) => BinOp::Rem,
                _ => return Some(left),
            };
            self.pos += 1;
            let right = self.binary(level + 1)?;
            self.grow()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Option<Expr> {
        let op = match self.peek() {
            Some(Tok::Not) => UnOp::Not,
            Some(Tok::Minus) => UnOp::Neg,
            _ => return self.postfix(),
        };
        self.pos += 1;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.too_deep = true;
            return None;
        }
        let e = self.unary();
        self.depth -= 1;
        Some(Expr::Unary(op, Box::new(e?)))
    }

    fn postfix(&mut self) -> Option<Expr> {
        let start = self.pos;
        let mut e = self.primary()?;
        loop {
            if self.eat(&Tok::Dot) {
                let field = key_of(&self.bump()?)?;
                self.grow()?;
                e = Expr::Member(Box::new(e), field);
            } else if self.peek() == Some(&Tok::LBrack) {
                self.pos += 1;
                let idx = self.expr()?;
                if !self.close(&Tok::RBrack) {
                    return None;
                }
                self.grow()?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else {
                // `a.b(x)`: no method calls. The `(` stays where it is (inside a list it
                // starts the next element); only the diagnostic is new.
                if self
                    .toks
                    .get(self.pos)
                    .is_some_and(|t| t.tok == Tok::LParen && self.toks[self.pos - 1].end == t.start)
                {
                    self.note_lost(start);
                }
                return Some(e);
            }
        }
    }

    /// Records the `( ... )` group at `pos` as lost. `start` is where its callee begins.
    fn note_lost(&mut self, start: usize) {
        if self.lost.len() >= MAX_LOST {
            return;
        }
        let paren = self.pos;
        self.skip_group();
        let end = std::mem::replace(&mut self.pos, paren);
        self.lost.push(LostCall { start, paren, end });
    }

    fn primary(&mut self) -> Option<Expr> {
        match self.bump()? {
            Tok::Null => Some(Expr::Null),
            Tok::True => Some(Expr::Bool(true)),
            Tok::False => Some(Expr::Bool(false)),
            Tok::Num(n) => Some(Expr::Num(n)),
            Tok::Str(s) => Some(Expr::Str(s)),
            Tok::LParen => {
                let e = self.expr()?;
                if !self.close(&Tok::RParen) {
                    return None;
                }
                Some(e)
            }
            Tok::LBrack => Some(Expr::Array(self.args(&Tok::RBrack)?)),
            Tok::LBrace => self.object(),
            Tok::State(name) => {
                if self.eat(&Tok::Eq) {
                    let v = self.expr()?;
                    return Some(Expr::Assign(name, Box::new(v)));
                }
                Some(Expr::State(name))
            }
            Tok::Ident(name) => {
                // `foo(x)` is not a call: the reference stays, the arguments are lost.
                self.lose_group();
                Some(Expr::Ref(name))
            }
            Tok::Type(name) => {
                if self.peek() != Some(&Tok::LParen) {
                    return Some(Expr::Ref(name));
                }
                if BUILTIN_FUNCTIONS.contains(&name.as_str())
                    || BUILTIN_ACTIONS.contains(&name.as_str())
                {
                    self.lose_group();
                    return Some(Expr::Ref(name));
                }
                self.pos += 1;
                let args = self.args(&Tok::RParen)?;
                Some(match name.as_str() {
                    "Query" => Expr::Query(args),
                    "Mutation" => Expr::Mutation(args),
                    "Action" => Expr::Actions(args),
                    _ => Expr::Comp(name, args),
                })
            }
            Tok::At(name) => {
                if !self.eat(&Tok::LParen) {
                    return None;
                }
                let args = self.args(&Tok::RParen)?;
                Some(if name == "Action" {
                    Expr::Actions(args)
                } else {
                    Expr::Call(name, args)
                })
            }
            _ => None,
        }
    }

    /// Arguments or array elements: commas optional, trailing commas ignored.
    fn args(&mut self, closer: &Tok) -> Option<Vec<Expr>> {
        let mut out = Vec::new();
        loop {
            if self.close(closer) {
                return Some(out);
            }
            if self.eat(&Tok::Comma) {
                continue;
            }
            out.push(self.expr()?);
        }
    }

    fn object(&mut self) -> Option<Expr> {
        let mut out = Vec::new();
        loop {
            if self.close(&Tok::RBrace) {
                return Some(Expr::Object(out));
            }
            if self.eat(&Tok::Comma) {
                continue;
            }
            let key = key_of(&self.bump()?).unwrap_or_else(|| "?".into());
            if !self.eat(&Tok::Colon) {
                return None;
            }
            let v = self.expr()?;
            out.push((key, v));
        }
    }

    /// Skip the argument list of a name that is not a call, and note it.
    fn lose_group(&mut self) {
        if self.peek() == Some(&Tok::LParen) {
            self.note_lost(self.pos - 1);
            self.skip_group();
        }
    }

    /// Skip a balanced `( ... )` group if one starts here.
    fn skip_group(&mut self) {
        if self.peek() != Some(&Tok::LParen) {
            return;
        }
        let mut depth = 0usize;
        while let Some(t) = self.peek() {
            match t {
                Tok::LParen | Tok::LBrack | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrack | Tok::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        self.pos += 1;
                        return;
                    }
                }
                _ => {}
            }
            self.pos += 1;
        }
    }
}

/// Object keys and member fields: names, strings, numbers, component names, `$` names.
fn key_of(t: &Tok) -> Option<String> {
    match t {
        Tok::Ident(s) | Tok::Type(s) | Tok::Str(s) => Some(s.clone()),
        Tok::State(s) => Some(s.trim_start_matches('$').to_string()),
        Tok::Num(n) => Some(number_to_string(*n)),
        Tok::True => Some("true".into()),
        Tok::False => Some("false".into()),
        Tok::Null => Some("null".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn stmts(src: &str, final_: bool) -> Vec<(String, Expr, bool)> {
        let l = lex(src);
        split(&l.tokens, l.unterminated_string, final_)
            .iter()
            .filter_map(|r| parse_statement(r).map(|(n, e)| (n, e, r.completed)))
            .collect()
    }

    #[test]
    fn precedence() {
        let s = stmts("a = 1 + 2 * 3", true);
        assert_eq!(
            s[0].1,
            Expr::Binary(
                BinOp::Add,
                Box::new(Expr::Num(1.0)),
                Box::new(Expr::Binary(
                    BinOp::Mul,
                    Box::new(Expr::Num(2.0)),
                    Box::new(Expr::Num(3.0))
                ))
            )
        );
    }

    #[test]
    fn multiline_ternary_waits_for_next_line() {
        let s = stmts("s = $n > 0\n", false);
        assert!(
            !s[0].2,
            "boundary is provisional until the next line arrives"
        );
        let s = stmts("s = $n > 0\n  ? \"a\"\n  : \"b\"\nt = 1", false);
        assert_eq!(s.len(), 2);
        assert!(matches!(s[0].1, Expr::Ternary(..)));
    }

    #[test]
    fn count_without_at_is_a_reference() {
        let s = stmts("a = Count(x)", true);
        assert_eq!(s[0].1, Expr::Ref("Count".into()));
    }

    #[test]
    fn implicit_closing() {
        let s = stmts("k = Stack([open", false);
        assert_eq!(
            s[0].1,
            Expr::Comp(
                "Stack".into(),
                vec![Expr::Array(vec![Expr::Ref("open".into())])]
            )
        );
    }

    #[test]
    fn depth_limit_fails_instead_of_overflowing() {
        let deep = format!("a = {}1{}", "(".repeat(5000), ")".repeat(5000));
        assert!(stmts(&deep, true).is_empty());
    }
}
