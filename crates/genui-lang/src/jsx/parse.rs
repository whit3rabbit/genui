//! Reads the reply into a tree: Markdown prose, tags, `{expressions}` and `{#blocks}`. Markup
//! and JavaScript nest inside each other (`{xs.map(x => <text>{x}</text>)}`), so one parser
//! reads both. It only builds the tree: nothing here knows the library or runs anything.

use std::rc::Rc;

use crate::number::is_js_whitespace;
use crate::parser::{BinOp, MAX_DEPTH, MAX_HEIGHT};

#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    Expr(Js),
    Element(Rc<Element>),
    Each(Rc<Each>),
    If(Rc<If>),
    /// Something that did not parse, and is reported. Text around it is not shown either.
    Bad,
}

#[derive(Debug)]
pub struct Element {
    /// Empty for a fragment, `<>...</>`.
    pub tag: String,
    pub attrs: Vec<(String, Attr)>,
    pub children: Vec<Node>,
    /// Where the opening tag is, for messages.
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Attr {
    /// `disabled`, with no value.
    Bare,
    Str(String),
    Expr(Js),
}

#[derive(Debug)]
pub struct Each {
    pub list: Js,
    pub item: Pattern,
    pub index: Option<String>,
    pub body: Vec<Node>,
    pub empty: Vec<Node>,
    pub span: Span,
}

#[derive(Debug)]
pub struct If {
    /// `{#if}`, then each `{:else if}`.
    pub branches: Vec<(Js, Vec<Node>)>,
    pub other: Vec<Node>,
    pub span: Span,
}

pub type Span = (usize, usize);

#[derive(Debug, Clone)]
pub struct Js {
    pub kind: Box<Kind>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Template(Vec<Js>),
    Array(Vec<Item>),
    Object(Vec<Prop>),
    Name(String),
    Member(Js, String),
    Index(Js, Js),
    Call(Js, Vec<Js>),
    Arrow(Rc<Func>),
    Not(Js),
    Neg(Js),
    Plus(Js),
    Binary(Op, Js, Js),
    Cond(Js, Js, Js),
    Markup(Node),
}

#[derive(Debug, Clone)]
pub enum Item {
    One(Js),
    Spread(Js),
}

#[derive(Debug, Clone)]
pub enum Prop {
    Field(String, Js),
    Computed(Js, Js),
    Spread(Js),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// The same in both languages, apart from comparing two strings.
    Bin(BinOp),
    Same,
    NotSame,
    Coalesce,
    Pow,
}

#[derive(Debug)]
pub struct Func {
    pub params: Vec<Pattern>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Const(Pattern, Js),
    Func(String, Rc<Func>),
    If(Js, Vec<Stmt>, Vec<Stmt>),
    Return(Option<Js>),
    Expr(Js),
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Name(String),
    Object(Vec<(String, Pattern)>),
    Array(Vec<Option<Pattern>>),
}

/// Something dropped. `text` is cut later.
#[derive(Debug)]
pub struct Problem {
    pub span: Span,
    pub message: String,
    /// The text ended here, so it is a problem only once the reply is finished.
    pub unfinished: bool,
}

/// One `{@body ...}` statement.
pub struct Body {
    pub stmt: Stmt,
    pub span: Span,
}

pub struct Page {
    pub nodes: Vec<Node>,
    pub bodies: Vec<Body>,
    pub problems: Vec<Problem>,
    /// The text ended inside something.
    pub incomplete: bool,
    pub too_deep: bool,
}

struct Fail {
    at: usize,
    message: String,
}
type P<T> = Result<T, Fail>;

struct Parser<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    depth: usize,
    height: usize,
    too_deep: bool,
    bodies: Vec<Body>,
    problems: Vec<Problem>,
    incomplete: bool,
    /// The tags and blocks (`#each`, `#if`) around the current position.
    open: Vec<String>,
}

pub fn parse(s: &str) -> Page {
    let mut p = Parser {
        s,
        b: s.as_bytes(),
        i: 0,
        depth: 0,
        height: 0,
        too_deep: false,
        bodies: Vec::new(),
        problems: Vec::new(),
        incomplete: false,
        open: Vec::new(),
    };
    let nodes = p.page();
    Page {
        nodes,
        bodies: p.bodies,
        problems: p.problems,
        incomplete: p.incomplete,
        too_deep: p.too_deep,
    }
}

/// What ended a run of nodes.
#[derive(Debug, PartialEq)]
enum End {
    Eof,
    /// `</tag>`, read past.
    Close(String),
    /// `{/each}`, `{:else}`, ..., read past: the text between the braces.
    Block(String),
}

enum Closes {
    Yes,
    Around,
    Nothing,
}

/// What encloses a run of nodes.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Page,
    /// Inside `{#each}` or `{#if}`, at page level (`true`) or inside a tag.
    Block(bool),
    Tag,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}
fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

impl Parser<'_> {
    fn peek(&self) -> u8 {
        self.b.get(self.i).copied().unwrap_or(0)
    }
    fn at(&self, t: &str) -> bool {
        self.b[self.i..].starts_with(t.as_bytes())
    }
    fn eof(&self) -> bool {
        self.i >= self.b.len()
    }
    fn char(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn fail<T>(&self, message: impl Into<String>) -> P<T> {
        Err(Fail {
            at: self.i,
            message: message.into(),
        })
    }

    /// The text ended at the failure, or in the middle of a token there: `=` may become
    /// `===`.
    fn ended(&self, f: &Fail) -> bool {
        self.b.len() - f.at.min(self.b.len()) <= 2
    }

    fn unexpected<T>(&self) -> P<T> {
        match self.char() {
            Some(c) => self.fail(format!("`{c}` is not supported here")),
            None => self.fail("the reply ends in the middle of this"),
        }
    }

    /// One nested construct. Both limits protect the stack: see `parser::MAX_HEIGHT`.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> P<T>) -> P<T> {
        if self.depth >= MAX_DEPTH {
            self.too_deep = true;
            return self.fail(format!("this nests deeper than {MAX_DEPTH} levels"));
        }
        self.depth += 1;
        let outside = std::mem::replace(&mut self.height, 0);
        let r = f(self);
        self.height = outside.max(self.height + 1);
        self.depth -= 1;
        r
    }

    fn grow(&mut self) -> P<()> {
        self.height += 1;
        if self.height > MAX_HEIGHT {
            self.too_deep = true;
            return self.fail(format!("this chains more than {MAX_HEIGHT} operators"));
        }
        Ok(())
    }

    // Markup

    fn page(&mut self) -> Vec<Node> {
        let mut out = Vec::new();
        loop {
            let (end, at) = self.nodes(&mut out, In::Page);
            if end == End::Eof {
                return out;
            }
            self.problem((at, self.i), "this closes nothing".into());
        }
    }

    fn problem(&mut self, span: Span, message: String) {
        self.problems.push(Problem {
            span,
            message,
            unfinished: false,
        });
    }

    /// Reports a failure in what began at `start` and moves past it. `false` when there is
    /// nothing left to read: the text ended inside it, or it nests too deep to go on.
    fn recover(&mut self, start: usize, f: Fail) -> bool {
        if self.too_deep || self.ended(&f) {
            let unfinished = !self.too_deep;
            self.incomplete |= unfinished;
            self.i = self.b.len();
            self.problems.push(Problem {
                span: (start, self.b.len()),
                message: f.message,
                unfinished,
            });
            return false;
        }
        self.i = self.past(start, f.at);
        self.problem((start, self.i), f.message);
        true
    }

    /// The end of the braces that open at or after `start` and contain `at`, or of the line
    /// when they do not close soon. The limit keeps a reply full of mistakes linear.
    fn past(&self, start: usize, at: usize) -> usize {
        const FAR: usize = 500;
        let mut open = 0usize;
        for (n, c) in self.b[start..].iter().enumerate().take(at - start + FAR) {
            match c {
                b'{' => open += 1,
                b'}' => {
                    open = open.saturating_sub(1);
                    if open == 0 && start + n >= at {
                        return start + n + 1;
                    }
                }
                // An attribute without braces.
                b' ' | b'\n' | b'>' if open == 0 && start + n > at => return start + n,
                _ => {}
            }
        }
        self.b[at..]
            .iter()
            .position(|c| *c == b'\n')
            .map_or(self.b.len(), |n| at + n + 1)
    }

    /// Reads into `out` up to what ends the run, and returns it with the position where it
    /// starts.
    fn nodes(&mut self, out: &mut Vec<Node>, inside: In) -> (End, usize) {
        let prose = matches!(inside, In::Page | In::Block(true));
        let mut text = String::new();
        let flush = |text: &mut String, out: &mut Vec<Node>| {
            if !text.is_empty() {
                let t = std::mem::take(text);
                out.push(Node::Text(if prose { t } else { decode(&t) }));
            }
        };
        while !self.eof() {
            let start = self.i;
            let read = match self.peek() {
                // Code is literal in prose: braces and tags in it are the reader's to see.
                b'`' if prose => {
                    self.i = self.code_end();
                    text.push_str(&self.s[start..self.i]);
                    continue;
                }
                b'<' if self.at("<!--") => {
                    let end = self.s[start..].find("-->");
                    self.i = end.map_or(self.b.len(), |n| start + n + 3);
                    continue;
                }
                b'<' if self.tag_follows() => {
                    flush(&mut text, out);
                    if self.at("</") {
                        self.i += 2;
                        let tag = self.tag_name();
                        match self.expect(b'>') {
                            Ok(()) => return (End::Close(tag), start),
                            Err(f) => Err(f),
                        }
                    } else {
                        self.markup().map(|n| out.push(n))
                    }
                }
                b'{' => {
                    flush(&mut text, out);
                    self.i += 1;
                    self.ws();
                    match self.peek() {
                        b'#' => self.block(start, prose).map(|n| out.push(n)),
                        b'@' => self.body(start, inside),
                        b'/' | b':' => {
                            let from = self.i;
                            match self.s[from..].find('}') {
                                Some(n) => {
                                    self.i = from + n + 1;
                                    let words: Vec<&str> =
                                        self.s[from..from + n].split_whitespace().collect();
                                    return (End::Block(words.join(" ")), start);
                                }
                                None => {
                                    self.i = self.b.len();
                                    self.unexpected()
                                }
                            }
                        }
                        // `{}` and `{/* a comment */}`.
                        b'}' => {
                            self.i += 1;
                            Ok(())
                        }
                        _ => self.expr().and_then(|e| {
                            self.expect(b'}')?;
                            out.push(Node::Expr(e));
                            Ok(())
                        }),
                    }
                }
                _ => {
                    let rest = &self.b[start + 1..];
                    let n = rest
                        .iter()
                        .position(|c| matches!(c, b'<' | b'{' | b'`'))
                        .unwrap_or(rest.len());
                    self.i = start + 1 + n;
                    text.push_str(&self.s[start..self.i]);
                    continue;
                }
            };
            if let Err(f) = read {
                if !self.recover(start, f) {
                    return (End::Eof, self.i);
                }
                out.push(Node::Bad);
            }
        }
        flush(&mut text, out);
        // After `too_deep` the rest is given up, not missing.
        self.incomplete |= inside != In::Page && !self.too_deep;
        (End::Eof, self.i)
    }

    /// Whether `end` belongs to this construct (`mine`) or closes one around it. In the
    /// second case the position goes back to it, and this construct ends early.
    fn closes(&mut self, end: &End, at: usize, span: Span, mine: &str) -> Closes {
        let (key, shown) = match end {
            End::Eof => return Closes::Yes,
            End::Close(t) => (t.clone(), format!("</{t}>")),
            End::Block(b) => {
                let key = match b.as_str() {
                    "/each" => "#each",
                    "/if" => "#if",
                    b if b.starts_with(":else if") => "#if",
                    ":else" => match self.open.iter().rfind(|o| o.starts_with('#')) {
                        Some(o) => o,
                        None => "",
                    },
                    _ => "",
                };
                (key.to_string(), format!("{{{b}}}"))
            }
        };
        if key == mine && self.open.last() == Some(&key) {
            return Closes::Yes;
        }
        if self.open.contains(&key) {
            self.problem(span, format!("this is not closed before `{shown}`"));
            self.i = at;
            return Closes::Around;
        }
        self.problem((at, self.i), format!("`{shown}` closes nothing"));
        Closes::Nothing
    }

    /// `<` starts a tag only before a name, `/name` or `>`. `a < b` and `<https://...>` are
    /// text.
    fn tag_follows(&self) -> bool {
        let mut rest = &self.b[self.i + 1..];
        if rest.first() == Some(&b'/') {
            rest = &rest[1..];
        }
        match rest.first() {
            None | Some(b'>') => true,
            Some(c) if c.is_ascii_alphabetic() => {
                let n = rest
                    .iter()
                    .position(|c| !tag_char(*c))
                    .unwrap_or(rest.len());
                !matches!(rest.get(n), Some(b':' | b'@'))
            }
            _ => false,
        }
    }

    /// Past the code span or fenced block that starts here, or past its backticks when it does
    /// not end (a span stays in its paragraph).
    fn code_end(&self) -> usize {
        let run = |i: usize| self.b[i..].iter().take_while(|c| **c == b'`').count();
        let from = self.i + run(self.i);
        let ticks = &self.s[self.i..from];
        let fence = ticks.len() >= 3 && (self.i == 0 || self.b[self.i - 1] == b'\n');
        match self.s[from..].find(ticks) {
            Some(n) if fence || !self.s[from..from + n].contains("\n\n") => {
                from + n + run(from + n)
            }
            None if fence => self.b.len(),
            _ => from,
        }
    }

    fn tag_name(&mut self) -> String {
        let from = self.i;
        while self.b.get(self.i).is_some_and(|c| tag_char(*c)) {
            self.i += 1;
        }
        self.s[from..self.i].to_string()
    }

    fn markup(&mut self) -> P<Node> {
        let start = self.i;
        self.nested(|p| p.element(start))
    }

    fn element(&mut self, start: usize) -> P<Node> {
        self.i = start + 1;
        let tag = self.tag_name();
        let mut attrs = Vec::new();
        // A bad attribute loses its element, not the page around it.
        let mut ok = true;
        let mut empty = matches!(tag.as_str(), "br" | "hr" | "img" | "input");
        loop {
            self.ws();
            match self.peek() {
                b'>' => {
                    self.i += 1;
                    break;
                }
                b'/' => {
                    self.i += 1;
                    self.expect(b'>')?;
                    empty = true;
                    break;
                }
                _ if self.eof() => return self.unexpected(),
                _ => {
                    let from = self.i;
                    match self.attr() {
                        Ok(a) => attrs.push(a),
                        Err(f) if self.ended(&f) || self.too_deep => return Err(f),
                        Err(f) => {
                            ok = false;
                            self.recover(from, f);
                        }
                    }
                }
            }
        }
        let span = (start, self.i);
        let mut children = Vec::new();
        if !empty {
            self.open.push(tag.clone());
            loop {
                let (end, at) = self.nodes(&mut children, In::Tag);
                match self.closes(&end, at, span, &tag) {
                    Closes::Yes | Closes::Around => break,
                    Closes::Nothing => {}
                }
            }
            self.open.pop();
        }
        Ok(if ok {
            Node::Element(Rc::new(Element {
                tag,
                attrs,
                children,
                span,
            }))
        } else {
            Node::Bad
        })
    }

    fn attr(&mut self) -> P<(String, Attr)> {
        if self.peek() == b'{' {
            return self.fail("`{...props}` is not supported: write each prop");
        }
        let from = self.i;
        while let Some(c) = self.char() {
            if !(is_ident(c) || matches!(c, '-' | ':')) {
                break;
            }
            self.i += c.len_utf8();
        }
        if self.i == from {
            return self.unexpected();
        }
        let name = self.s[from..self.i].to_string();
        self.ws();
        if self.peek() != b'=' {
            return Ok((name, Attr::Bare));
        }
        self.i += 1;
        self.ws();
        let value = match self.peek() {
            q @ (b'"' | b'\'') => {
                let from = self.i + 1;
                let Some(n) = self.s[from..].find(q as char) else {
                    self.i = self.b.len();
                    return self.unexpected();
                };
                self.i = from + n + 1;
                Attr::Str(decode(&self.s[from..from + n]))
            }
            b'{' => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(b'}')?;
                Attr::Expr(e)
            }
            _ => return self.unexpected(),
        };
        Ok((name, value))
    }

    /// `{#each}` or `{#if}`. When its head does not parse, its body is still read past.
    fn block(&mut self, start: usize, prose: bool) -> P<Node> {
        self.i += 1;
        let word = self.ident().unwrap_or_default();
        let key = format!("#{word}");
        self.nested(|p| match word.as_str() {
            "each" => {
                let head = p.each_head();
                let ok = match head {
                    Ok(h) => Some(h),
                    Err(f) => {
                        if !p.recover(start, f) {
                            return Ok(Node::Bad);
                        }
                        None
                    }
                };
                let span = (start, p.i);
                let (mut body, mut empty) = (Vec::new(), Vec::new());
                let mut in_else = false;
                p.open.push(key.clone());
                loop {
                    let into = if in_else { &mut empty } else { &mut body };
                    let (end, at) = p.nodes(into, In::Block(prose));
                    match p.closes(&end, at, span, &key) {
                        Closes::Yes if end == End::Block(":else".into()) => in_else = true,
                        Closes::Yes | Closes::Around => break,
                        Closes::Nothing => {}
                    }
                }
                p.open.pop();
                Ok(ok.map_or(Node::Bad, |(list, item, index)| {
                    Node::Each(Rc::new(Each {
                        list,
                        item,
                        index,
                        body,
                        empty,
                        span,
                    }))
                }))
            }
            "if" => {
                let mut ok = true;
                let mut head = |p: &mut Self, start: usize| -> Option<Js> {
                    let cond = p.expr().and_then(|c| p.expect(b'}').map(|()| c));
                    match cond {
                        Ok(c) => Some(c),
                        Err(f) => {
                            ok = false;
                            p.recover(start, f).then_some(Js {
                                kind: Box::new(Kind::Null),
                                span: (start, p.i),
                            })
                        }
                    }
                };
                let Some(cond) = head(p, start) else {
                    return Ok(Node::Bad);
                };
                let span = (start, p.i);
                let mut branches = vec![(cond, Vec::new())];
                let mut other: Option<Vec<Node>> = None;
                p.open.push(key.clone());
                loop {
                    let into = match &mut other {
                        Some(o) => o,
                        None => &mut branches.last_mut().expect("one is always there").1,
                    };
                    let (end, at) = p.nodes(into, In::Block(prose));
                    match (p.closes(&end, at, span, &key), &end) {
                        (Closes::Yes, End::Block(b)) if b == ":else" => other = Some(Vec::new()),
                        (Closes::Yes, End::Block(b)) if b.starts_with(":else if") => {
                            // Read it again, as an expression this time.
                            p.i = at + 1;
                            p.ws();
                            p.i += ":else".len();
                            p.ws();
                            p.i += "if".len();
                            match head(p, at) {
                                Some(c) => branches.push((c, Vec::new())),
                                None => break,
                            }
                        }
                        (Closes::Nothing, _) => {}
                        _ => break,
                    }
                }
                p.open.pop();
                Ok(if ok {
                    Node::If(Rc::new(If {
                        branches,
                        other: other.unwrap_or_default(),
                        span,
                    }))
                } else {
                    Node::Bad
                })
            }
            _ => p.fail(format!("`{{{key}}}` is not supported")),
        })
    }

    fn each_head(&mut self) -> P<(Js, Pattern, Option<String>)> {
        let list = self.expr()?;
        if !self.word("as") {
            return self.fail("write `{#each list as item}`");
        }
        let item = self.pattern()?;
        let index = if self.eat(b',') {
            Some(self.name()?)
        } else {
            None
        };
        // `(item.id)`: a key, which genui does not need.
        if self.eat(b'(') {
            self.expr()?;
            self.expect(b')')?;
        }
        self.expect(b'}')?;
        Ok((list, item, index))
    }

    fn body(&mut self, start: usize, inside: In) -> P<()> {
        self.i += 1;
        let word = self.ident().unwrap_or_default();
        if word != "body" {
            return self.fail(format!("`{{@{word}}}` is not supported"));
        }
        let mut stmts = Vec::new();
        loop {
            while self.eat(b';') {}
            self.ws();
            if self.peek() == b'}' {
                self.i += 1;
                break;
            }
            let from = self.i;
            let first = stmts.len();
            self.stmt(&mut stmts)?;
            let span = (from, self.i);
            self.ws();
            if self.eof() {
                // `seats * 2` may be the start of `seats * 29`.
                return self.unexpected();
            }
            let new: Vec<Stmt> = stmts.drain(first..).collect();
            for stmt in new {
                if inside == In::Page {
                    self.bodies.push(Body { stmt, span });
                } else {
                    self.problem(
                        (start, self.i),
                        "`{@body}` works only at the top level, outside tags and blocks".into(),
                    );
                }
            }
        }
        Ok(())
    }

    // JavaScript

    /// White space and comments.
    fn ws(&mut self) {
        loop {
            match self.peek() {
                b' ' | b'\t' | b'\n' | b'\r' => self.i += 1,
                b'/' if self.at("//") => {
                    self.i = self.s[self.i..]
                        .find('\n')
                        .map_or(self.b.len(), |n| self.i + n);
                }
                b'/' if self.at("/*") => {
                    self.i = self.s[self.i..]
                        .find("*/")
                        .map_or(self.b.len(), |n| self.i + n + 2);
                }
                c if c >= 0x80 => match self.char() {
                    Some(c) if is_js_whitespace(c) => self.i += c.len_utf8(),
                    _ => return,
                },
                _ => return,
            }
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.peek() == c && !self.eof() {
            self.i += 1;
            return true;
        }
        false
    }

    fn expect(&mut self, c: u8) -> P<()> {
        if self.eat(c) {
            return Ok(());
        }
        self.unexpected()
    }

    fn ident(&mut self) -> Option<String> {
        let from = self.i;
        if !self.char().is_some_and(is_ident_start) {
            return None;
        }
        while let Some(c) = self.char().filter(|c| is_ident(*c)) {
            self.i += c.len_utf8();
        }
        Some(self.s[from..self.i].to_string())
    }

    fn name(&mut self) -> P<String> {
        self.ws();
        match self.ident() {
            Some(n) => Ok(n),
            None => self.unexpected(),
        }
    }

    /// A keyword, when it stands here as a whole word.
    fn word(&mut self, w: &str) -> bool {
        self.ws();
        let after = self.i + w.len();
        if self.at(w) && !self.s[after..].chars().next().is_some_and(is_ident) {
            self.i = after;
            return true;
        }
        false
    }

    fn pattern(&mut self) -> P<Pattern> {
        self.ws();
        match self.peek() {
            b'{' => self.nested(|p| {
                p.i += 1;
                let mut out = Vec::new();
                while !p.eat(b'}') {
                    let key = p.name()?;
                    let to = if p.eat(b':') {
                        p.pattern()?
                    } else {
                        Pattern::Name(key.clone())
                    };
                    out.push((key, to));
                    if !p.eat(b',') {
                        p.expect(b'}')?;
                        break;
                    }
                }
                Ok(Pattern::Object(out))
            }),
            b'[' => self.nested(|p| {
                p.i += 1;
                let mut out = Vec::new();
                while !p.eat(b']') {
                    if p.eat(b',') {
                        out.push(None);
                        continue;
                    }
                    out.push(Some(p.pattern()?));
                    if !p.eat(b',') {
                        p.expect(b']')?;
                        break;
                    }
                }
                Ok(Pattern::Array(out))
            }),
            _ => Ok(Pattern::Name(self.name()?)),
        }
    }

    fn block_stmts(&mut self) -> P<Vec<Stmt>> {
        self.expect(b'{')?;
        let mut out = Vec::new();
        loop {
            while self.eat(b';') {}
            if self.eat(b'}') {
                return Ok(out);
            }
            self.stmt(&mut out)?;
        }
    }

    fn stmt(&mut self, out: &mut Vec<Stmt>) -> P<()> {
        self.nested(|p| {
            if p.word("const") || p.word("let") || p.word("var") {
                loop {
                    let to = p.pattern()?;
                    p.expect(b'=')?;
                    let value = p.expr()?;
                    out.push(Stmt::Const(to, value));
                    if !p.eat(b',') {
                        return Ok(());
                    }
                }
            }
            if p.word("function") {
                let name = p.name()?;
                p.expect(b'(')?;
                let params = p.params()?;
                let body = p.block_stmts()?;
                out.push(Stmt::Func(name, Rc::new(Func { params, body })));
                return Ok(());
            }
            if p.word("return") {
                p.ws();
                let value = if matches!(p.peek(), b';' | b'}') {
                    None
                } else {
                    Some(p.expr()?)
                };
                out.push(Stmt::Return(value));
                return Ok(());
            }
            if p.word("if") {
                p.expect(b'(')?;
                let cond = p.expr()?;
                p.expect(b')')?;
                let then = p.branch()?;
                while p.eat(b';') {}
                let other = if p.word("else") {
                    p.branch()?
                } else {
                    Vec::new()
                };
                out.push(Stmt::If(cond, then, other));
                return Ok(());
            }
            for w in [
                "for", "while", "do", "switch", "try", "throw", "class", "async", "import",
                "export",
            ] {
                let from = p.i;
                if p.word(w) {
                    p.i = from;
                    return p.fail(format!("`{w}` is not supported"));
                }
            }
            let e = p.expr()?;
            p.ws();
            if p.peek() == b'=' {
                return p.fail("a variable cannot be assigned: use `useState` and its setter");
            }
            out.push(Stmt::Expr(e));
            Ok(())
        })
    }

    fn branch(&mut self) -> P<Vec<Stmt>> {
        self.ws();
        if self.peek() == b'{' {
            return self.block_stmts();
        }
        let mut out = Vec::new();
        self.stmt(&mut out)?;
        Ok(out)
    }

    /// Parameters up to and past the `)`.
    fn params(&mut self) -> P<Vec<Pattern>> {
        let mut out = Vec::new();
        while !self.eat(b')') {
            out.push(self.pattern()?);
            if !self.eat(b',') {
                self.expect(b')')?;
                break;
            }
        }
        Ok(out)
    }

    fn js(&self, from: usize, kind: Kind) -> Js {
        Js {
            kind: Box::new(kind),
            span: (from, self.i),
        }
    }

    fn expr(&mut self) -> P<Js> {
        self.nested(|p| {
            p.ws();
            let from = p.i;
            if let Some(f) = p.arrow()? {
                return Ok(p.js(from, Kind::Arrow(Rc::new(f))));
            }
            let cond = p.binary(0)?;
            p.ws();
            if p.peek() != b'?' {
                return Ok(cond);
            }
            p.i += 1;
            let then = p.expr()?;
            p.expect(b':')?;
            let other = p.expr()?;
            Ok(p.js(from, Kind::Cond(cond, then, other)))
        })
    }

    /// `x => ...` or `(a, b) => ...`. Anything else leaves the position as it was. A wrong
    /// guess costs one short second read: parameters hold no parentheses.
    fn arrow(&mut self) -> P<Option<Func>> {
        let from = self.i;
        let (problems, too_deep) = (self.problems.len(), self.too_deep);
        let params = if self.eat(b'(') {
            self.params().ok()
        } else {
            self.ident().map(|n| vec![Pattern::Name(n)])
        };
        self.ws();
        if params.is_some() && matches!(&self.s[self.i..], "" | "=") {
            // The arrow may still come.
            self.i = self.b.len();
            return self.unexpected();
        }
        let Some(params) = params.filter(|_| self.at("=>")) else {
            self.i = from;
            self.problems.truncate(problems);
            self.too_deep = too_deep;
            return Ok(None);
        };
        self.i += 2;
        self.ws();
        let body = if self.peek() == b'{' {
            self.block_stmts()?
        } else {
            vec![Stmt::Return(Some(self.expr()?))]
        };
        Ok(Some(Func { params, body }))
    }

    fn operator(&self) -> Option<(Op, u8, usize)> {
        use BinOp::*;
        // Longest first.
        const OPS: [(&str, Op, u8); 17] = [
            ("===", Op::Same, 3),
            ("!==", Op::NotSame, 3),
            ("??", Op::Coalesce, 1),
            ("||", Op::Bin(Or), 1),
            ("&&", Op::Bin(And), 2),
            ("==", Op::Bin(Eq), 3),
            ("!=", Op::Bin(Ne), 3),
            ("<=", Op::Bin(Le), 4),
            (">=", Op::Bin(Ge), 4),
            ("**", Op::Pow, 7),
            ("<", Op::Bin(Lt), 4),
            (">", Op::Bin(Gt), 4),
            ("+", Op::Bin(Add), 5),
            ("-", Op::Bin(Sub), 5),
            ("*", Op::Bin(Mul), 6),
            ("/", Op::Bin(Div), 6),
            ("%", Op::Bin(Rem), 6),
        ];
        // Operators genui has no meaning for, which would otherwise read as a shorter one.
        for bad in ["<<", ">>", "++", "--", "+=", "-=", "*=", "/=", "%="] {
            if self.at(bad) {
                return None;
            }
        }
        OPS.iter()
            .find(|(t, ..)| self.at(t))
            .map(|(t, op, level)| (*op, *level, t.len()))
    }

    fn binary(&mut self, min: u8) -> P<Js> {
        self.ws();
        let from = self.i;
        let mut left = self.unary()?;
        loop {
            self.ws();
            let Some((op, level, len)) = self.operator().filter(|o| o.1 >= min) else {
                return Ok(left);
            };
            self.i += len;
            // `**` groups to the right.
            let right = if op == Op::Pow {
                self.nested(|p| p.binary(level))?
            } else {
                self.binary(level + 1)?
            };
            self.grow()?;
            left = self.js(from, Kind::Binary(op, left, right));
        }
    }

    fn unary(&mut self) -> P<Js> {
        self.ws();
        let from = self.i;
        let kind: fn(Js) -> Kind = match self.peek() {
            b'!' => Kind::Not,
            b'-' if !self.at("--") => Kind::Neg,
            b'+' if !self.at("++") => Kind::Plus,
            _ => return self.postfix(),
        };
        self.i += 1;
        let e = self.nested(Self::unary)?;
        Ok(self.js(from, kind(e)))
    }

    fn postfix(&mut self) -> P<Js> {
        let from = self.i;
        let mut e = self.primary()?;
        loop {
            self.ws();
            let c = self.peek();
            // Values read past null as null, so `a?.b` is `a.b`.
            let optional = c == b'?'
                && self.at("?.")
                && !self.b.get(self.i + 2).is_some_and(u8::is_ascii_digit);
            if optional {
                self.i += 2;
            }
            match if optional { self.peek() } else { c } {
                b'[' => {
                    self.i += 1;
                    let i = self.expr()?;
                    self.expect(b']')?;
                    e = self.js(from, Kind::Index(e, i));
                }
                b'(' => {
                    self.i += 1;
                    let args = self.args()?;
                    e = self.js(from, Kind::Call(e, args));
                }
                b'.' if !optional => {
                    self.i += 1;
                    let name = self.name()?;
                    e = self.js(from, Kind::Member(e, name));
                }
                _ if optional => {
                    let name = self.name()?;
                    e = self.js(from, Kind::Member(e, name));
                }
                _ => return Ok(e),
            }
            self.grow()?;
        }
    }

    fn args(&mut self) -> P<Vec<Js>> {
        let mut out = Vec::new();
        while !self.eat(b')') {
            if self.at("...") {
                return self.fail("`...` is not supported in a call");
            }
            out.push(self.expr()?);
            if !self.eat(b',') {
                self.expect(b')')?;
                break;
            }
        }
        Ok(out)
    }

    fn primary(&mut self) -> P<Js> {
        self.ws();
        let from = self.i;
        let kind = match self.peek() {
            b'(' => {
                self.i += 1;
                let e = self.expr()?;
                self.expect(b')')?;
                return Ok(e);
            }
            b'[' => {
                self.i += 1;
                let mut out = Vec::new();
                while !self.eat(b']') {
                    let spread = self.at("...");
                    if spread {
                        self.i += 3;
                    }
                    let e = self.expr()?;
                    out.push(if spread {
                        Item::Spread(e)
                    } else {
                        Item::One(e)
                    });
                    if !self.eat(b',') {
                        self.expect(b']')?;
                        break;
                    }
                }
                Kind::Array(out)
            }
            b'{' => {
                self.i += 1;
                let mut out = Vec::new();
                while !self.eat(b'}') {
                    out.push(self.prop()?);
                    if !self.eat(b',') {
                        self.expect(b'}')?;
                        break;
                    }
                }
                Kind::Object(out)
            }
            q @ (b'"' | b'\'') => Kind::Str(self.string(q)?),
            b'`' => Kind::Template(self.template()?),
            b'<' if self.tag_follows() => Kind::Markup(self.markup()?),
            c if c.is_ascii_digit()
                || c == b'.' && self.b.get(self.i + 1).is_some_and(u8::is_ascii_digit) =>
            {
                Kind::Num(self.number()?)
            }
            _ => match self.ident().as_deref() {
                Some("null" | "undefined") => Kind::Null,
                Some("true") => Kind::Bool(true),
                Some("false") => Kind::Bool(false),
                Some(
                    w @ ("new" | "typeof" | "await" | "async" | "function" | "delete" | "void"
                    | "yield" | "this"),
                ) => {
                    self.i = from;
                    return self.fail(format!("`{w}` is not supported"));
                }
                Some(n) => Kind::Name(n.to_string()),
                None => return self.unexpected(),
            },
        };
        Ok(self.js(from, kind))
    }

    fn prop(&mut self) -> P<Prop> {
        self.ws();
        let from = self.i;
        if self.at("...") {
            self.i += 3;
            return Ok(Prop::Spread(self.expr()?));
        }
        let key = match self.peek() {
            b'[' => {
                self.i += 1;
                let k = self.expr()?;
                self.expect(b']')?;
                self.expect(b':')?;
                return Ok(Prop::Computed(k, self.expr()?));
            }
            q @ (b'"' | b'\'') => self.string(q)?,
            c if c.is_ascii_digit() => crate::number::number_to_string(self.number()?),
            _ => {
                let name = self.name()?;
                self.ws();
                if matches!(self.peek(), b',' | b'}') {
                    let v = self.js(from, Kind::Name(name.clone()));
                    return Ok(Prop::Field(name, v));
                }
                name
            }
        };
        self.expect(b':')?;
        Ok(Prop::Field(key, self.expr()?))
    }

    fn number(&mut self) -> P<f64> {
        let from = self.i;
        while matches!(self.peek(), b'0'..=b'9' | b'.' | b'_')
            || matches!(self.peek(), b'e' | b'E') && self.i > from
            || matches!(self.peek(), b'+' | b'-')
                && self.i > from
                && matches!(self.b[self.i - 1], b'e' | b'E')
        {
            self.i += 1;
        }
        let text = self.s[from..self.i].replace('_', "");
        match text.parse::<f64>() {
            Ok(n) if n.is_finite() && !self.char().is_some_and(is_ident) => Ok(n),
            _ => {
                let n = &self.s[from..self.i];
                self.fail(format!("`{n}` is not a number genui reads"))
            }
        }
    }

    fn string(&mut self, quote: u8) -> P<String> {
        self.i += 1;
        let mut out = String::new();
        loop {
            match self.char() {
                None => return self.unexpected(),
                Some('\n') => return self.fail("the string is not closed on its line"),
                Some(c) if c as u32 == u32::from(quote) => {
                    self.i += 1;
                    return Ok(out);
                }
                Some('\\') => self.escape(&mut out)?,
                Some(c) => {
                    out.push(c);
                    self.i += c.len_utf8();
                }
            }
        }
    }

    fn escape(&mut self, out: &mut String) -> P<()> {
        self.i += 1;
        let Some(c) = self.char() else {
            return self.unexpected();
        };
        self.i += c.len_utf8();
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '\n' => {}
            'u' | 'x' => {
                let mut unit = self.hex(c)?;
                // A surrogate pair is one character.
                if (0xD800..0xDC00).contains(&unit) && self.at("\\u") {
                    self.i += 2;
                    let low = self.hex('u')?;
                    if (0xDC00..0xE000).contains(&low) {
                        unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                    }
                }
                out.push(char::from_u32(unit).unwrap_or('\u{FFFD}'));
            }
            c => out.push(c),
        }
        Ok(())
    }

    fn hex(&mut self, kind: char) -> P<u32> {
        let (from, to) = if self.peek() == b'{' {
            let Some(n) = self.s[self.i..].find('}').filter(|n| *n <= 7) else {
                return self.fail("the escape is not closed");
            };
            let from = self.i + 1;
            self.i += n + 1;
            (from, self.i - 1)
        } else {
            let from = self.i;
            let want = if kind == 'x' { 2 } else { 4 };
            while self.i < from + want && self.peek().is_ascii_hexdigit() {
                self.i += 1;
            }
            (from, self.i)
        };
        match u32::from_str_radix(&self.s[from..to], 16) {
            Ok(n) => Ok(n),
            Err(_) => self.fail("the escape is not a character"),
        }
    }

    fn template(&mut self) -> P<Vec<Js>> {
        self.i += 1;
        let mut out = Vec::new();
        let mut text = String::new();
        let mut from = self.i;
        loop {
            match self.char() {
                None => return self.unexpected(),
                Some('\\') => self.escape(&mut text)?,
                Some(c) => {
                    let end = c == '`';
                    if end || self.at("${") {
                        if !text.is_empty() {
                            let t = std::mem::take(&mut text);
                            out.push(self.js(from, Kind::Str(t)));
                        }
                        self.i += if end { 1 } else { 2 };
                        if end {
                            return Ok(out);
                        }
                        out.push(self.expr()?);
                        self.expect(b'}')?;
                        from = self.i;
                    } else {
                        text.push(c);
                        self.i += c.len_utf8();
                    }
                }
            }
        }
    }
}

fn tag_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')
}

/// The entities a model writes in tag text. Prose keeps its own: it is Markdown.
fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(n) = rest.find('&') {
        out.push_str(&rest[..n]);
        rest = &rest[n..];
        // The longest name read here has 8 characters.
        let end = rest.bytes().take(10).position(|c| c == b';');
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{A0}'),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => n.parse(),
                };
                char::from_u32(code.ok()?)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}
