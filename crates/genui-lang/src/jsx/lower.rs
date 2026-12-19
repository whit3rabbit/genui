//! Turns the tree into the statements OpenUI Lang has, so validation, limits, state, actions
//! and streaming are the ones every other page gets. No JavaScript runs: what has no exact
//! equivalent is refused, and takes the element or statement around it along.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::Value as Json;

use super::parse::*;
use super::{Iter, JsOp};
use crate::library::{Callable, Library, Slot};
use crate::parser::{BinOp, Expr, UnOp};

/// Nodes one page may become. Functions are copied into their calls, so a short text can ask
/// for an endless page.
const MAX_WORK: usize = 200_000;
/// Evaluation stops at 128 levels, and this recurses as deep.
const MAX_LEVELS: usize = 128;
const MAX_BODY: usize = 64;

/// Something refused or ignored.
pub struct Found {
    pub code: &'static str,
    pub severity: &'static str,
    pub id: Option<String>,
    pub span: Span,
    pub message: String,
    pub hint: Option<String>,
}

pub struct Lowered {
    pub stmts: Vec<(String, Expr)>,
    pub found: Vec<Found>,
    pub too_large: bool,
}

/// Why an element or statement is left out.
struct No {
    span: Span,
    message: String,
}
type R<T> = Result<T, No>;

fn no<T>(span: Span, message: impl Into<String>) -> R<T> {
    Err(No {
        span,
        message: message.into(),
    })
}

#[derive(Clone)]
enum Bind {
    Expr(Expr),
    /// The argument of an event handler.
    Event,
}

/// The event handler being read.
#[derive(Default)]
struct Handler {
    /// Evaluated when the click arrives, before any step runs.
    lets: Vec<(String, Expr)>,
    seen: HashMap<String, String>,
    /// A step before this one writes state.
    wrote: bool,
}

struct Lower<'a> {
    lib: &'a Library,
    src: &'a str,
    final_: bool,
    /// Names without case and dashes, as tags write them, to names in the library.
    tags: HashMap<String, &'a str>,
    states: HashSet<String>,
    setters: HashMap<String, String>,
    funcs: HashMap<String, Rc<Func>>,
    consts: HashSet<String>,
    scope: Vec<(String, Bind)>,
    inside: Vec<String>,
    handler: Handler,
    submit: Option<Expr>,
    locals: usize,
    work: usize,
    level: usize,
    id: Option<String>,
    found: Vec<Found>,
    too_large: bool,
}

pub fn lower(page: &Page, src: &str, lib: &Library, final_: bool) -> Lowered {
    let mut l = Lower {
        lib,
        src,
        final_,
        // The first of two names that read the same wins; an exact one is tried before.
        tags: lib
            .components
            .keys()
            .rev()
            .map(|k| (plain(k), k.as_str()))
            .collect(),
        states: HashSet::new(),
        setters: HashMap::new(),
        funcs: HashMap::new(),
        consts: HashSet::new(),
        scope: Vec::new(),
        inside: Vec::new(),
        handler: Handler::default(),
        submit: None,
        locals: 0,
        work: 0,
        level: 0,
        id: None,
        found: Vec::new(),
        too_large: false,
    };
    for p in &page.problems {
        if final_ || !p.unfinished {
            l.report(p.span, p.message.clone());
        }
    }
    // Markup may call a function written after it, so names come first.
    for b in &page.bodies {
        l.declare(&b.stmt);
    }
    let mut stmts = Vec::new();
    for b in &page.bodies {
        l.statement(b, &mut stmts);
    }
    l.id = None;
    if let Some(root) = l.root(&page.nodes) {
        stmts.push(("root".into(), root));
    }
    Lowered {
        stmts,
        found: l.found,
        too_large: l.too_large,
    }
}

/// `radio-group`, `RadioGroup` and `radio_group` are one name.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The statement a top-level name becomes. `root` is the page, and `$` marks state.
fn stmt_name(n: &str) -> String {
    if n == "root" || n.contains('$') {
        format!("{}'", n.replace('$', "'"))
    } else {
        n.to_string()
    }
}

fn pattern_names(p: &Pattern, out: &mut HashSet<String>) {
    match p {
        Pattern::Name(n) => {
            out.insert(n.clone());
        }
        Pattern::Object(f) => f.iter().for_each(|(_, p)| pattern_names(p, out)),
        Pattern::Array(f) => f.iter().flatten().for_each(|p| pattern_names(p, out)),
    }
}

/// The last name of `useState` or `DIL.useState`.
fn callee(j: &Js) -> Option<(&str, &[Js])> {
    match &*j.kind {
        Kind::Call(f, args) => match &*f.kind {
            Kind::Name(n) => Some((n, args)),
            Kind::Member(o, n) if matches!(&*o.kind, Kind::Name(_)) => Some((n, args)),
            _ => None,
        },
        _ => None,
    }
}

fn arrow_of(j: &Js) -> Option<&Rc<Func>> {
    match &*j.kind {
        Kind::Arrow(f) => Some(f),
        _ => match callee(j)? {
            ("useCallback", [f, ..]) => arrow_of(f),
            _ => None,
        },
    }
}

/// Every path through the statements returns.
fn returns(s: &[Stmt]) -> bool {
    match s.last() {
        Some(Stmt::Return(_)) => true,
        Some(Stmt::If(_, a, b)) => returns(a) && returns(b),
        _ => false,
    }
}

/// A value that costs nothing to repeat.
fn trivial(e: &Expr) -> bool {
    match e {
        Expr::Null | Expr::Bool(_) | Expr::Num(_) | Expr::Ref(_) | Expr::State(_) => true,
        Expr::Str(s) => s.len() <= 64,
        Expr::Js(JsOp::Value, a) => a.iter().all(trivial),
        Expr::Index(a, b) => trivial(a) && trivial(b),
        _ => false,
    }
}

fn weight(e: &Expr) -> usize {
    1 + match e {
        Expr::Str(s) => s.len() / 64,
        Expr::Array(a)
        | Expr::Comp(_, a)
        | Expr::Call(_, a)
        | Expr::Actions(a)
        | Expr::Query(a)
        | Expr::Mutation(a)
        | Expr::Js(_, a) => a.iter().map(weight).sum(),
        Expr::Object(o) => o.iter().map(|(_, v)| weight(v)).sum(),
        Expr::Assign(_, a) | Expr::Member(a, _) | Expr::Unary(_, a) => weight(a),
        Expr::Index(a, b) | Expr::Binary(_, a, b) => weight(a) + weight(b),
        Expr::Ternary(a, b, c) => weight(a) + weight(b) + weight(c),
        _ => 0,
    }
}

fn js(op: JsOp, args: Vec<Expr>) -> Expr {
    Expr::Js(op, args)
}
fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary(op, Box::new(a), Box::new(b))
}
fn cond(c: Expr, a: Expr, b: Expr) -> Expr {
    Expr::Ternary(Box::new(c), Box::new(a), Box::new(b))
}
fn get(o: Expr, k: Expr) -> Expr {
    Expr::Index(Box::new(o), Box::new(k))
}
fn wrap(lets: Vec<(String, Expr)>, body: Expr) -> Expr {
    lets.into_iter()
        .rev()
        .fold(body, |b, (n, v)| js(JsOp::Let(n), vec![v, b]))
}

/// Children as a plain list when nothing in it can be a list or empty.
fn list(items: Vec<Expr>) -> Expr {
    if items.iter().all(|e| matches!(e, Expr::Comp(..))) {
        Expr::Array(items)
    } else {
        js(JsOp::Children, items)
    }
}

fn text(parts: Vec<Expr>) -> Expr {
    let mut out: Vec<Expr> = Vec::new();
    for p in parts {
        match (out.last_mut(), p) {
            (Some(Expr::Str(a)), Expr::Str(b)) => a.push_str(&b),
            (_, p) => out.push(p),
        }
    }
    match out.as_slice() {
        [] => Expr::Str(String::new()),
        [Expr::Str(_)] => out.remove(0),
        _ => js(JsOp::Text, out),
    }
}

/// JSX drops the line breaks and indentation around text, and joins its lines with a space.
fn lines(s: &str) -> String {
    let all: Vec<&str> = s.split('\n').collect();
    let last = all.len() - 1;
    let space = [' ', '\t', '\r'];
    let kept: Vec<&str> = all
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let l = if i > 0 {
                l.trim_start_matches(space)
            } else {
                l
            };
            if i < last {
                l.trim_end_matches(space)
            } else {
                l
            }
        })
        .filter(|l| !l.is_empty())
        .collect();
    kept.join(" ")
}

impl<'a> Lower<'a> {
    fn report(&mut self, span: Span, message: String) {
        self.found.push(Found {
            code: "unsupported-syntax",
            severity: "error",
            id: self.id.clone(),
            span,
            message,
            hint: None,
        });
    }

    fn refuse(&mut self, n: No) {
        // Past the limit everything fails, and the limit is the one thing to say.
        if !self.too_large {
            self.report(n.span, n.message);
        }
    }

    fn fresh(&mut self, name: &str) -> String {
        self.locals += 1;
        // `#` is in no name, so a local can never meet a statement or another local.
        format!("{name}#{}", self.locals)
    }

    fn spend(&mut self, n: usize, span: Span) -> R<()> {
        self.work += n;
        if self.work > MAX_WORK {
            self.too_large = true;
            return no(span, "the page is too large");
        }
        Ok(())
    }

    fn enter_level(&mut self, span: Span) -> R<()> {
        self.spend(1, span)?;
        if self.level >= MAX_LEVELS {
            return no(
                span,
                format!("this nests or chains deeper than {MAX_LEVELS} levels"),
            );
        }
        self.level += 1;
        Ok(())
    }

    fn deeper<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.enter_level(span)?;
        let r = f(self);
        self.level -= 1;
        r
    }

    // Declarations

    fn declare(&mut self, s: &Stmt) {
        match s {
            Stmt::Func(n, f) => {
                self.funcs.insert(n.clone(), Rc::clone(f));
            }
            Stmt::Const(p, v) => {
                if let (Some(("useState", _)), Pattern::Array(names)) = (callee(v), p) {
                    if let Some(Some(Pattern::Name(s))) = names.first() {
                        self.states.insert(s.clone());
                        if let Some(Some(Pattern::Name(set))) = names.get(1) {
                            self.setters.insert(set.clone(), s.clone());
                        }
                        return;
                    }
                }
                if let (Some(f), Pattern::Name(n)) = (arrow_of(v), p) {
                    self.funcs.insert(n.clone(), Rc::clone(f));
                    return;
                }
                pattern_names(p, &mut self.consts);
            }
            _ => {}
        }
    }

    fn statement(&mut self, b: &Body, out: &mut Vec<(String, Expr)>) {
        self.id = None;
        let r = match &b.stmt {
            Stmt::Func(..) => return,
            Stmt::Const(p, v) => {
                if let Pattern::Name(n) = p {
                    self.id = Some(n.clone());
                }
                self.constant(p, v, out)
            }
            Stmt::Expr(e) if matches!(callee(e), Some(("useEffect" | "useLayoutEffect", _))) => no(
                b.span,
                "`useEffect` is not supported: compute the value with `const`",
            ),
            _ => no(
                b.span,
                "only `const` and `function` work in `{@body}`: genui runs no code",
            ),
        };
        if let Err(n) = r {
            self.refuse(n);
        }
    }

    fn constant(&mut self, p: &Pattern, v: &Js, out: &mut Vec<(String, Expr)>) -> R<()> {
        if let Some(("useState", args)) = callee(v) {
            let Pattern::Array(names) = p else {
                return no(v.span, "write `const [value, setValue] = useState(...)`");
            };
            let Some(Some(Pattern::Name(s))) = names.first() else {
                return no(v.span, "write `const [value, setValue] = useState(...)`");
            };
            self.id = Some(s.clone());
            let init = match args.first() {
                None => Expr::Null,
                // `useState(() => ...)`
                Some(a) => match arrow_of(a) {
                    Some(f) => self.block_value(&f.body, a.span)?,
                    None => self.value(a)?,
                },
            };
            out.push((format!("${s}"), init));
            return Ok(());
        }
        if arrow_of(v).is_some() && matches!(p, Pattern::Name(_)) {
            return Ok(());
        }
        let e = self.value(v)?;
        if let Pattern::Name(n) = p {
            out.push((stmt_name(n), e));
            return Ok(());
        }
        // One statement for the whole, and one per name that reads its part.
        let whole = self.fresh("parts").replace('#', "'");
        let mut binds = Vec::new();
        bind(p, Expr::Ref(whole.clone()), &mut binds);
        out.push((whole, e));
        for (n, b) in binds {
            if let Bind::Expr(e) = b {
                out.push((stmt_name(&n), e));
            }
        }
        Ok(())
    }

    // Markup

    fn root(&mut self, nodes: &[Node]) -> Option<Expr> {
        let mut items = self.blocks(nodes, true);
        let root = self.lib.root.clone().unwrap_or_default();
        match items.as_slice() {
            [] => return None,
            [Expr::Comp(n, _)] if *n == root || root.is_empty() => return items.pop(),
            _ => {}
        }
        let def = self.lib.components.get(&root);
        let slot = def.and_then(|d| Some((d, self.list_param(d, &[])?)));
        let Some((def, at)) = slot else {
            let what = format!("`{root}`, the library's root, cannot hold this page");
            self.report((0, self.src.len()), what);
            return None;
        };
        Some(Expr::Comp(def.name.clone(), place(at, list(items))))
    }

    /// Children that are elements. Text between them becomes a text component.
    fn blocks(&mut self, nodes: &[Node], prose: bool) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut run: Vec<&Node> = Vec::new();
        for n in nodes {
            if let Node::Text(_) | Node::Bad = n {
                run.push(n);
                continue;
            }
            if let Node::Expr(j) = n {
                if !self.has_markup(j) {
                    run.push(n);
                    continue;
                }
            }
            self.run(&std::mem::take(&mut run), prose, &mut out);
            out.extend(match n {
                Node::Element(e) => self.element(e),
                Node::Each(e) => self.each(e, |l, body| Ok(list(l.blocks(body, prose)))),
                Node::If(i) => self.choose(i, |l, body| Ok(list(l.blocks(body, prose)))),
                Node::Expr(j) => self.try_value(j),
                Node::Text(_) | Node::Bad => None,
            });
        }
        self.run(&run, prose, &mut out);
        out
    }

    /// Text and expressions with no element between them.
    fn run(&mut self, nodes: &[&Node], prose: bool, out: &mut Vec<Expr>) {
        // Part of the text is missing, and the rest may read as something else.
        if nodes.iter().any(|n| matches!(n, Node::Bad)) {
            return;
        }
        let blank = |n: &&Node| matches!(n, Node::Text(t) if t.trim().is_empty());
        if nodes
            .iter()
            .any(|n| matches!(n, Node::Text(_)) && !blank(n))
        {
            let mut parts = Vec::new();
            for n in nodes {
                match n {
                    Node::Text(t) => {
                        parts.push(Expr::Str(if prose { t.clone() } else { lines(t) }))
                    }
                    Node::Expr(j) => match self.try_value(j) {
                        Some(e) => parts.push(e),
                        None => return,
                    },
                    _ => {}
                }
            }
            if let Some(Expr::Str(s)) = parts.first_mut() {
                *s = s.trim_start().to_string();
            }
            if let Some(Expr::Str(s)) = parts.last_mut() {
                *s = s.trim_end().to_string();
            }
            parts.retain(|p| !matches!(p, Expr::Str(s) if s.is_empty()));
            out.extend(self.as_text(text(parts), prose));
            return;
        }
        // Alone, an expression may be a list of elements, a text or a number.
        for n in nodes {
            let Node::Expr(j) = n else { continue };
            let Some(e) = self.try_value(j) else { continue };
            if matches!(e, Expr::Str(_)) {
                out.extend(self.as_text(e, prose));
                continue;
            }
            let v = self.fresh("text");
            if let Some(shown) = self.as_text(Expr::Ref(v.clone()), prose) {
                out.push(js(JsOp::Show(v), vec![e, shown]));
            }
        }
    }

    /// The component that shows `e`: Markdown for prose, plain text inside tags.
    fn as_text(&mut self, e: Expr, prose: bool) -> Option<Expr> {
        let names = if prose {
            ["markdown", "text"]
        } else {
            ["text", "markdown"]
        };
        for n in names {
            let Some(def) = self.component(n) else {
                continue;
            };
            if let Some(i) = self.text_param(def, &[]) {
                return Some(Expr::Comp(def.name.clone(), place(i, e)));
            }
        }
        if self.final_
            && !self
                .found
                .iter()
                .any(|f| f.message.starts_with("the library has no"))
        {
            self.found.push(Found {
                code: "unsupported-syntax",
                severity: "error",
                id: None,
                span: (0, 0),
                message: "the library has no `Text` or `Markdown` component to show text".into(),
                hint: None,
            });
        }
        None
    }

    fn component(&self, tag: &str) -> Option<&'a Callable> {
        let lib = self.lib;
        lib.components
            .get(tag)
            .or_else(|| lib.components.get(*self.tags.get(&plain(tag))?))
    }

    fn each(&mut self, e: &Each, body: impl Fn(&mut Self, &[Node]) -> R<Expr>) -> Option<Expr> {
        let r = self.deeper(e.span, |l| {
            let items = l.value(&e.list)?;
            let (item, index) = (l.fresh("item"), l.fresh("i"));
            let kept = l.scope.len();
            let mut binds = Vec::new();
            bind(&e.item, Expr::Ref(item.clone()), &mut binds);
            l.scope.append(&mut binds);
            if let Some(i) = &e.index {
                l.scope
                    .push((i.clone(), Bind::Expr(Expr::Ref(index.clone()))));
            }
            let each = body(l, &e.body);
            l.scope.truncate(kept);
            let empty = if e.empty.is_empty() {
                None
            } else {
                l.spend(weight(&items), e.span)?;
                let count = js(JsOp::Call("length"), vec![items.clone()]);
                Some((count, body(l, &e.empty)?))
            };
            let each = js(JsOp::Iter(Iter::Map, item, index), vec![items, each?]);
            Ok(match empty {
                Some((count, other)) => cond(count, each, other),
                None => each,
            })
        });
        self.ok(r)
    }

    fn choose(&mut self, i: &If, body: impl Fn(&mut Self, &[Node]) -> R<Expr>) -> Option<Expr> {
        let r = self.deeper(i.span, |l| {
            // `{:else if}` nests to the right, one level each.
            if i.branches.len() > MAX_BODY {
                return no(i.span, format!("more than {MAX_BODY} branches"));
            }
            let mut out = body(l, &i.other)?;
            for (c, nodes) in i.branches.iter().rev() {
                out = cond(l.value(c)?, body(l, nodes)?, out);
            }
            Ok(out)
        });
        self.ok(r)
    }

    fn ok<T>(&mut self, r: R<T>) -> Option<T> {
        r.map_err(|n| self.refuse(n)).ok()
    }

    fn try_value(&mut self, j: &Js) -> Option<Expr> {
        let r = self.value(j);
        self.ok(r)
    }

    fn element(&mut self, e: &Element) -> Option<Expr> {
        let r = self.deeper(e.span, |l| l.build(e));
        self.ok(r)
    }

    fn build(&mut self, e: &Element) -> R<Expr> {
        if e.tag.is_empty() {
            return Ok(js(JsOp::Children, self.blocks(&e.children, false)));
        }
        let Some(def) = self.component(&e.tag) else {
            // The library check reports it, with the names there are.
            return Ok(Expr::Comp(e.tag.clone(), Vec::new()));
        };
        let lib = self.lib;
        let mut args: Vec<Option<Expr>> = vec![None; def.params.len()];
        let action = def
            .params
            .iter()
            .position(|p| lib.slot(&p.schema) == Slot::Action);
        let mut change: Option<&Attr> = None;
        let mut bound: Option<(usize, &Js)> = None;
        let outer = self.submit.take();
        let mut submit = None;

        for (name, v) in &e.attrs {
            let at = def.params.iter().position(|p| p.name == *name).or_else(|| {
                let n = plain(name);
                def.params.iter().position(|p| plain(&p.name) == n)
            });
            let event = name
                .strip_prefix("on")
                .filter(|r| r.starts_with(|c: char| c.is_ascii_uppercase()));
            let handles = match (at, event) {
                (Some(i), _) if lib.slot(&def.params[i].schema) == Slot::Action => Some(i),
                (None, Some("Click" | "Press" | "Tap" | "Submit")) => action,
                _ => None,
            };
            if let Some(i) = handles {
                args[i] = Some(match v {
                    Attr::Expr(j) => self.handler(j)?,
                    _ => return no(e.span, format!("`{name}` must be a function")),
                });
                continue;
            }
            match (at, event) {
                (Some(i), _) => {
                    let p = &def.params[i];
                    args[i] = Some(match v {
                        Attr::Bare => Expr::Bool(true),
                        Attr::Str(s) => Expr::Str(s.clone()),
                        Attr::Expr(j) => {
                            if p.bindable {
                                bound = Some((i, j));
                            }
                            match self.value(j)? {
                                // Without `onChange` the control shows the value and cannot
                                // change it.
                                Expr::State(s) if p.bindable => {
                                    js(JsOp::Value, vec![Expr::State(s)])
                                }
                                // `front={<Text>Hi</Text>}`, where the prop takes a list.
                                e if draws(j) && takes(lib, &p.schema, "array") => {
                                    js(JsOp::Children, vec![e])
                                }
                                e => e,
                            }
                        }
                    });
                }
                (None, Some("Change" | "Input" | "ValueChange" | "CheckedChange")) => {
                    change = Some(v);
                }
                (None, Some("Submit")) => {
                    let Attr::Expr(j) = v else {
                        return no(e.span, "`onSubmit` must be a function");
                    };
                    submit = Some(self.handler(j)?);
                }
                _ if matches!(name.as_str(), "key" | "ref") => {}
                _ if action.is_some()
                    && (name == "submit"
                        || name == "type" && matches!(v, Attr::Str(t) if t == "submit")) =>
                {
                    if let (Some(i), Some(h)) = (action, &outer) {
                        self.work += weight(h);
                        args[i] = Some(h.clone());
                    }
                }
                _ => {
                    let names: Vec<&str> = def.params.iter().map(|p| p.name.as_str()).collect();
                    self.found.push(Found {
                        code: "unknown-prop",
                        // A dead button misleads. A missing style does not.
                        severity: if event.is_some() { "error" } else { "warning" },
                        id: None,
                        span: e.span,
                        message: format!("`<{}>` has no `{name}`, so it is ignored", e.tag),
                        hint: Some(format!("Props: {}", names.join(", "))),
                    });
                }
            }
        }
        if let Some(c) = change {
            let state = match (bound, c) {
                (Some((i, value)), Attr::Expr(h)) => self.binding(value, h).map(|s| (i, s)),
                _ => None,
            };
            let Some((i, s)) = state else {
                return no(
                    e.span,
                    "`onChange` can only store the new value in the state that the control \
                     shows: `value={x} onChange={setX}`",
                );
            };
            args[i] = Some(Expr::State(format!("${s}")));
        }

        self.submit = submit.or_else(|| outer.clone());
        let r = self.content(e, def, &mut args);
        self.submit = outer;
        r?;
        while args.last().is_some_and(Option::is_none) {
            args.pop();
        }
        Ok(Expr::Comp(
            def.name.clone(),
            args.into_iter().map(|a| a.unwrap_or(Expr::Null)).collect(),
        ))
    }

    /// The state `value={x} onChange={...}` binds, when the handler does just that.
    fn binding(&self, value: &Js, handler: &Js) -> Option<String> {
        let Kind::Name(state) = &*value.kind else {
            return None;
        };
        if !self.states.contains(state) || self.scope.iter().any(|(n, _)| n == state) {
            return None;
        }
        let sets = |f: &Js| match &*f.kind {
            Kind::Name(n) => {
                self.setters.get(n) == Some(state) && !self.scope.iter().any(|(s, _)| s == n)
            }
            _ => false,
        };
        if sets(handler) {
            return Some(state.clone());
        }
        let f = arrow_of(handler)?;
        let ([Pattern::Name(p)], [Stmt::Return(Some(call)) | Stmt::Expr(call)]) =
            (f.params.as_slice(), f.body.as_slice())
        else {
            return None;
        };
        let Kind::Call(f, args) = &*call.kind else {
            return None;
        };
        let [a] = args.as_slice() else { return None };
        let is = |j: &Js, n: &str| matches!(&*j.kind, Kind::Name(x) if x == n);
        // `v`, `e.value`, `e.target.value`, `e.target.checked`
        let new = is(a, p)
            || match &*a.kind {
                Kind::Member(o, k) if matches!(k.as_str(), "value" | "checked") => {
                    is(o, p)
                        || matches!(&*o.kind, Kind::Member(e, t) if is(e, p)
                            && matches!(t.as_str(), "target" | "currentTarget"))
                }
                _ => false,
            };
        (sets(f) && new).then(|| state.clone())
    }

    /// Puts what is between the tags into the param meant for it.
    fn content(&mut self, e: &Element, def: &'a Callable, args: &mut [Option<Expr>]) -> R<()> {
        let blank = |n: &Node| matches!(n, Node::Text(t) if t.trim().is_empty());
        if e.children.iter().all(blank) {
            return Ok(());
        }
        let lib = self.lib;
        if self.only_text(&e.children) {
            if let Some(i) = self.text_param(def, args) {
                // Line breaks mean something in code and Markdown.
                let raw = matches!(def.params[i].name.as_str(), "code" | "tex")
                    || plain(&def.name) == "markdown";
                let mut parts = self.inline(&e.children, raw, false, e)?;
                if raw {
                    if let Some(Expr::Str(s)) = parts.first_mut() {
                        *s = s.trim_start_matches(['\n', '\r']).to_string();
                    }
                    if let Some(Expr::Str(s)) = parts.last_mut() {
                        *s = s.trim_end().to_string();
                    }
                }
                args[i] = Some(text(parts));
                return Ok(());
            }
        }
        if let Some(i) = self.list_param(def, args) {
            args[i] = Some(if takes(lib, &def.params[i].schema, "string") {
                js(JsOp::Children, self.inline(&e.children, false, true, e)?)
            } else {
                list(self.blocks(&e.children, false))
            });
            return Ok(());
        }
        // `children: Component`, one element.
        let one = def
            .params
            .iter()
            .position(|p| lib.slot(&p.schema) == Slot::Component);
        if let Some(i) = one.filter(|i| args[*i].is_none()) {
            let mut items = self.blocks(&e.children, false);
            if items.len() == 1 {
                args[i] = items.pop();
                return Ok(());
            }
            return no(e.span, format!("`<{}>` holds one element", e.tag));
        }
        no(
            e.span,
            if def
                .params
                .iter()
                .any(|p| takes(lib, &p.schema, "string") && !p.bindable)
            {
                format!("`<{}>` holds text only, not tags", e.tag)
            } else {
                format!("`<{}>` takes nothing between its tags", e.tag)
            },
        )
    }

    fn has_markup(&self, j: &Js) -> bool {
        let s = &self.src[j.span.0..j.span.1];
        s.contains("</") || s.contains("/>")
    }

    fn only_text(&self, nodes: &[Node]) -> bool {
        nodes.iter().all(|n| match n {
            Node::Text(_) | Node::Bad => true,
            Node::Expr(j) => !self.has_markup(j),
            Node::Element(_) => false,
            Node::Each(e) => self.only_text(&e.body) && self.only_text(&e.empty),
            Node::If(i) => {
                i.branches.iter().all(|(_, b)| self.only_text(b)) && self.only_text(&i.other)
            }
        })
    }

    /// Content that is text, with elements in it where the param allows them.
    fn inline(&mut self, nodes: &[Node], raw: bool, tags: bool, of: &Element) -> R<Vec<Expr>> {
        let mut out = Vec::new();
        for n in nodes {
            match n {
                Node::Text(t) => {
                    let t = if raw { t.clone() } else { lines(t) };
                    if !t.is_empty() {
                        out.push(Expr::Str(t));
                    }
                }
                Node::Expr(j) => out.push(self.value(j)?),
                Node::Element(e) if tags => out.extend(self.element(e)),
                Node::Each(_) | Node::If(_) => {
                    let join = |v: Vec<Expr>| {
                        if tags {
                            js(JsOp::Children, v)
                        } else {
                            text(v)
                        }
                    };
                    let body = |l: &mut Self, b: &[Node]| Ok(join(l.inline(b, raw, tags, of)?));
                    let part = match n {
                        Node::Each(e) => self.each(e, body),
                        Node::If(i) => self.choose(i, body),
                        _ => None,
                    };
                    match part {
                        Some(p) => out.push(p),
                        // It is reported, and text without it could mislead.
                        None => return no(of.span, "part of its content is not supported"),
                    }
                }
                Node::Element(_) => return no(of.span, format!("`<{}>` holds text only", of.tag)),
                Node::Bad => return no(of.span, "part of its content is not supported"),
            }
        }
        Ok(out)
    }

    /// The param text between the tags is for: one with a telling name, or the first
    /// required one that takes a string.
    fn text_param(&self, def: &Callable, args: &[Option<Expr>]) -> Option<usize> {
        let fits = |i: &usize| {
            let p = &def.params[*i];
            args.get(*i).is_none_or(Option::is_none)
                && !p.bindable
                && takes(self.lib, &p.schema, "string")
        };
        let telling = |i: &usize| {
            matches!(
                def.params[*i].name.as_str(),
                "text" | "label" | "title" | "content" | "children"
            )
        };
        let n = def.params.len();
        (0..n)
            .find(|i| telling(i) && fits(i))
            .or_else(|| (0..n).find(|i| def.params[*i].required && fits(i)))
    }

    fn list_param(&self, def: &Callable, args: &[Option<Expr>]) -> Option<usize> {
        let free = |i: usize| args.get(i).is_none_or(Option::is_none);
        let fits = |i: usize| {
            let p = &def.params[i];
            free(i) && !p.bindable && takes(self.lib, &p.schema, "array")
        };
        let n = def.params.len();
        (0..n)
            .find(|i| def.params[*i].name == "children" && fits(*i))
            .or_else(|| (0..n).find(|i| def.params[*i].required && fits(*i)))
    }

    // Event handlers

    fn handler(&mut self, j: &Js) -> R<Expr> {
        let outer = std::mem::take(&mut self.handler);
        let mut steps = Vec::new();
        let r = self.run_handler(j, &mut steps);
        let h = std::mem::replace(&mut self.handler, outer);
        r?;
        Ok(wrap(h.lets, Expr::Actions(steps)))
    }

    fn run_handler(&mut self, j: &Js, out: &mut Vec<Expr>) -> R<()> {
        match &*j.kind {
            Kind::Null => Ok(()),
            Kind::Name(n) if self.setters.contains_key(n) => {
                no(j.span, format!("say what to store: `() => {n}(...)`"))
            }
            Kind::Name(_) => self.call_step(j, &[], j.span, out),
            Kind::Cond(c, a, b) => {
                let c = self.value(c)?;
                let (mut x, mut y) = (Vec::new(), Vec::new());
                self.run_handler(a, &mut x)?;
                self.run_handler(b, &mut y)?;
                out.push(cond(c, Expr::Actions(x), Expr::Actions(y)));
                Ok(())
            }
            _ => match arrow_of(j) {
                Some(f) => {
                    let kept = self.scope.len();
                    for p in &f.params {
                        if let Pattern::Name(n) = p {
                            self.scope.push((n.clone(), Bind::Event));
                        }
                    }
                    let r = self.steps(&f.body, j.span, out);
                    self.scope.truncate(kept);
                    r
                }
                None => no(j.span, "an event handler must be a function: `() => ...`"),
            },
        }
    }

    fn steps(&mut self, body: &[Stmt], span: Span, out: &mut Vec<Expr>) -> R<()> {
        if body.len() > MAX_BODY {
            return no(span, format!("more than {MAX_BODY} statements"));
        }
        let kept = self.scope.len();
        let r = self.deeper(span, |l| {
            for (i, s) in body.iter().enumerate() {
                match s {
                    Stmt::Const(p, v) => {
                        let v = l.value(v)?;
                        let v = l.held(v);
                        let mut binds = Vec::new();
                        bind(p, v, &mut binds);
                        l.scope.append(&mut binds);
                    }
                    Stmt::Expr(e) | Stmt::Return(Some(e)) => {
                        l.step(e, out)?;
                        if matches!(s, Stmt::Return(_)) {
                            return Ok(());
                        }
                    }
                    Stmt::Return(None) => return Ok(()),
                    Stmt::If(c, then, other) => {
                        let c = l.value(c)?;
                        let (mut a, mut b) = (Vec::new(), Vec::new());
                        l.steps(then, span, &mut a)?;
                        // After `if (x) return;` the rest belongs to the other case.
                        let done = returns(then);
                        if done {
                            let mut rest = other.clone();
                            rest.extend_from_slice(&body[i + 1..]);
                            l.steps(&rest, span, &mut b)?;
                        } else {
                            l.steps(other, span, &mut b)?;
                        }
                        out.push(cond(c, Expr::Actions(a), Expr::Actions(b)));
                        if done {
                            return Ok(());
                        }
                    }
                    Stmt::Func(..) => {
                        return no(span, "a function must be at the top level, in `{@body}`")
                    }
                }
            }
            Ok(())
        });
        self.scope.truncate(kept);
        r
    }

    /// A value of the moment the click arrives.
    fn held(&mut self, v: Expr) -> Expr {
        if matches!(&v, Expr::Ref(n) if n.contains('#')) {
            return v;
        }
        let n = self.fresh("const");
        self.handler.lets.push((n.clone(), v));
        Expr::Ref(n)
    }

    fn step(&mut self, j: &Js, out: &mut Vec<Expr>) -> R<()> {
        self.deeper(j.span, |l| match &*j.kind {
            Kind::Null => Ok(()),
            Kind::Call(f, args) => l.call_step(f, args, j.span, out),
            Kind::Cond(c, a, b) => {
                let c = l.value(c)?;
                let (mut x, mut y) = (Vec::new(), Vec::new());
                l.step(a, &mut x)?;
                l.step(b, &mut y)?;
                out.push(cond(c, Expr::Actions(x), Expr::Actions(y)));
                Ok(())
            }
            Kind::Binary(Op::Bin(BinOp::And), c, a) => {
                let c = l.value(c)?;
                let mut x = Vec::new();
                l.step(a, &mut x)?;
                out.push(cond(c, Expr::Actions(x), Expr::Null));
                Ok(())
            }
            _ => no(
                j.span,
                "an event handler can only call a state setter, one of your functions, \
                 or an action of the app",
            ),
        })
    }

    fn call_step(&mut self, f: &Js, args: &[Js], span: Span, out: &mut Vec<Expr>) -> R<()> {
        match &*f.kind {
            Kind::Name(n) if !self.scope.iter().any(|(s, _)| s == n) => {
                if let Some(s) = self.setters.get(n).cloned() {
                    return self.set(&s, args, span, out);
                }
                if let Some(func) = self.funcs.get(n).cloned() {
                    return self.enter(n, span, |l| {
                        let mut binds = Vec::new();
                        for (i, p) in func.params.iter().enumerate() {
                            let v = match args.get(i) {
                                Some(a) => l.value(a)?,
                                None => Expr::Null,
                            };
                            let v = if trivial(&v) { v } else { l.held(v) };
                            bind(p, v, &mut binds);
                        }
                        let outer = std::mem::replace(&mut l.scope, binds);
                        let r = l.steps(&func.body, span, out);
                        l.scope = outer;
                        r
                    });
                }
                if n == "action" {
                    if let Some(Js { kind, .. }) = args.first() {
                        if let Kind::Str(name) = &**kind {
                            return self.host(name, &args[1..], span, out);
                        }
                    }
                }
                if !self.final_ {
                    // Its `{@body}` line may still come.
                    return Ok(());
                }
            }
            Kind::Member(o, m) => {
                if let Kind::Name(o) = &*o.kind {
                    let event = self
                        .scope
                        .iter()
                        .any(|(n, b)| n == o && matches!(b, Bind::Event));
                    if event && matches!(m.as_str(), "preventDefault" | "stopPropagation") {
                        return Ok(());
                    }
                    if matches!(o.as_str(), "GenUI" | "DIL") {
                        return self.host(m, args, span, out);
                    }
                }
            }
            _ => {}
        }
        let what = &self.src[f.span.0..f.span.1];
        no(
            span,
            format!(
                "`{}` is not a state setter, one of your functions, or an action of the app",
                crate::diagnostics::clip(what)
            ),
        )
    }

    /// Something the app does: `GenUI.openUrl(url)` or `action("openUrl", url)`.
    fn host(&mut self, name: &str, args: &[Js], span: Span, out: &mut Vec<Expr>) -> R<()> {
        let known = match name {
            "issueNewTurn" => Some("ToAssistant".to_string()),
            "openUrl" => Some("OpenUrl".to_string()),
            _ => {
                let n = plain(name);
                self.lib.actions.keys().find(|k| plain(k) == n).cloned()
            }
        };
        let Some(known) = known else {
            return no(span, format!("the app has no action `{name}`"));
        };
        let args = args.iter().map(|a| self.value(a)).collect::<R<Vec<_>>>()?;
        if args.is_empty() && matches!(name, "issueNewTurn" | "openUrl") {
            return no(span, format!("`{name}` needs a value"));
        }
        out.push(Expr::Call(known, args));
        Ok(())
    }

    fn set(&mut self, state: &str, args: &[Js], span: Span, out: &mut Vec<Expr>) -> R<()> {
        let target = Expr::State(format!("${state}"));
        let mut v = match args.first() {
            None => Expr::Null,
            Some(a) => match arrow_of(a) {
                // `setX(x => x + 1)`: the value the steps before this one left.
                Some(f) => {
                    let kept = self.scope.len();
                    let mut binds = Vec::new();
                    if let Some(p) = f.params.first() {
                        bind(p, js(JsOp::Value, vec![target.clone()]), &mut binds);
                    }
                    self.scope.append(&mut binds);
                    let r = self.block_value(&f.body, span);
                    self.scope.truncate(kept);
                    r?
                }
                None => self.value(a)?,
            },
        };
        // A handler sees the state of its render, whatever its own steps wrote. A `@Set`
        // reads the current state, so what it reads after another one is taken before.
        if self.handler.wrote {
            self.before(&mut v);
        }
        self.handler.wrote = true;
        out.push(Expr::Call("Set".into(), vec![target, v]));
        Ok(())
    }

    fn before(&mut self, e: &mut Expr) {
        match e {
            Expr::State(n) | Expr::Ref(n) if !n.contains('#') => {
                let local = match self.handler.seen.get(n) {
                    Some(l) => l.clone(),
                    None => {
                        let l = self.fresh("was");
                        self.handler.seen.insert(n.clone(), l.clone());
                        self.handler.lets.push((l.clone(), e.clone()));
                        l
                    }
                };
                *e = Expr::Ref(local);
            }
            Expr::Js(JsOp::Value, _) => {}
            Expr::Array(a) | Expr::Comp(_, a) | Expr::Call(_, a) | Expr::Js(_, a) => {
                a.iter_mut().for_each(|x| self.before(x));
            }
            Expr::Object(o) => o.iter_mut().for_each(|(_, x)| self.before(x)),
            Expr::Member(a, _) | Expr::Unary(_, a) => self.before(a),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => {
                self.before(a);
                self.before(b);
            }
            Expr::Ternary(a, b, c) => {
                self.before(a);
                self.before(b);
                self.before(c);
            }
            _ => {}
        }
    }

    // Values

    fn enter<T>(&mut self, name: &str, span: Span, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.inside.iter().any(|n| n == name) {
            return no(
                span,
                format!("`{name}` calls itself, which is not supported"),
            );
        }
        self.inside.push(name.to_string());
        let r = self.deeper(span, f);
        self.inside.pop();
        r
    }

    /// The value a function body returns.
    fn block_value(&mut self, body: &[Stmt], span: Span) -> R<Expr> {
        if body.len() > MAX_BODY {
            return no(span, format!("more than {MAX_BODY} statements"));
        }
        self.deeper(span, |l| match body.first() {
            None | Some(Stmt::Return(None)) => Ok(Expr::Null),
            Some(Stmt::Return(Some(v))) => l.value(v),
            Some(Stmt::Const(p, v)) => {
                let v = l.value(v)?;
                let mut lets = Vec::new();
                let v = if trivial(&v) {
                    v
                } else {
                    let n = l.fresh("const");
                    lets.push((n.clone(), v));
                    Expr::Ref(n)
                };
                let kept = l.scope.len();
                let mut binds = Vec::new();
                bind(p, v, &mut binds);
                l.scope.append(&mut binds);
                let rest = l.block_value(&body[1..], span);
                l.scope.truncate(kept);
                Ok(wrap(lets, rest?))
            }
            Some(Stmt::If(c, then, other)) => {
                if !returns(then) {
                    return no(span, "every `if` in this function must return a value");
                }
                let c = l.value(c)?;
                let a = l.block_value(then, span)?;
                let mut rest = other.clone();
                rest.extend_from_slice(&body[1..]);
                Ok(cond(c, a, l.block_value(&rest, span)?))
            }
            Some(Stmt::Expr(_) | Stmt::Func(..)) => no(
                span,
                "this function can only use `const`, `if` and `return`",
            ),
        })
    }

    fn lookup(&mut self, n: &str, span: Span) -> R<Expr> {
        if let Some((_, b)) = self.scope.iter().rev().find(|(s, _)| s == n) {
            return match b.clone() {
                Bind::Expr(e) => {
                    self.spend(weight(&e), span)?;
                    Ok(e)
                }
                Bind::Event => no(span, "the event has no value genui can read"),
            };
        }
        if self.states.contains(n) {
            return Ok(Expr::State(format!("${n}")));
        }
        if self.consts.contains(n) {
            return Ok(Expr::Ref(stmt_name(n)));
        }
        if self.setters.contains_key(n) {
            return no(span, format!("`{n}` works only in an event handler"));
        }
        if self.funcs.contains_key(n) {
            return no(span, format!("`{n}` is a function: call it"));
        }
        if matches!(
            n,
            "window"
                | "document"
                | "Date"
                | "Math"
                | "Object"
                | "Array"
                | "JSON"
                | "Promise"
                | "Intl"
                | "globalThis"
                | "GenUI"
                | "DIL"
                | "NaN"
                | "Infinity"
                | "Number"
                | "String"
                | "Boolean"
        ) {
            return no(span, format!("`{n}` is not supported here"));
        }
        // Reported as unresolved, unless it is still to come.
        Ok(Expr::Ref(stmt_name(n)))
    }

    fn value(&mut self, j: &Js) -> R<Expr> {
        self.enter_level(j.span)?;
        let r = self.value_inner(j);
        self.level -= 1;
        r
    }

    fn values(&mut self, a: &[Js]) -> R<Vec<Expr>> {
        a.iter().map(|j| self.value(j)).collect()
    }

    /// Each kind has its own function: this recurses, and one function for all of them needs
    /// the stack of all of them at every level.
    fn value_inner(&mut self, j: &Js) -> R<Expr> {
        match &*j.kind {
            Kind::Null => Ok(Expr::Null),
            Kind::Bool(b) => Ok(Expr::Bool(*b)),
            Kind::Num(n) => Ok(Expr::Num(*n)),
            Kind::Str(s) => Ok(Expr::Str(s.clone())),
            Kind::Template(parts) => self.template(parts),
            Kind::Array(items) => self.array(items),
            Kind::Object(props) => self.object(props),
            Kind::Name(n) => self.lookup(n, j.span),
            Kind::Member(o, k) => self.member(o, k, j.span),
            Kind::Index(o, i) => self.two(JsOp::Get, o, i),
            Kind::Not(e) => self.one(e, |e| Expr::Unary(UnOp::Not, Box::new(e))),
            Kind::Neg(e) => self.one(e, |e| match e {
                Expr::Num(n) => Expr::Num(-n),
                e => Expr::Unary(UnOp::Neg, Box::new(e)),
            }),
            Kind::Plus(e) => self.one(e, |e| js(JsOp::Call("Number"), vec![e])),
            Kind::Binary(op, a, b) => self.binary(*op, a, b),
            Kind::Cond(c, a, b) => self.ternary(c, a, b),
            Kind::Arrow(_) => no(j.span, "a function cannot be used as a value here"),
            Kind::Markup(Node::Element(e)) => Ok(self.element(e).unwrap_or(Expr::Null)),
            Kind::Markup(_) => Ok(Expr::Null),
            Kind::Call(f, args) => self.call(j, f, args),
        }
    }

    fn one(&mut self, e: &Js, f: fn(Expr) -> Expr) -> R<Expr> {
        self.value(e).map(f)
    }

    fn two(&mut self, op: JsOp, a: &Js, b: &Js) -> R<Expr> {
        let a = self.value(a)?;
        self.value(b).map(|b| js(op, vec![a, b]))
    }

    fn ternary(&mut self, c: &Js, a: &Js, b: &Js) -> R<Expr> {
        let c = self.value(c)?;
        let a = self.value(a)?;
        self.value(b).map(|b| cond(c, a, b))
    }

    fn binary(&mut self, op: Op, a: &Js, b: &Js) -> R<Expr> {
        let a = self.value(a)?;
        self.value(b).map(|b| operation(op, a, b))
    }

    fn template(&mut self, parts: &[Js]) -> R<Expr> {
        let parts = self.values(parts)?;
        Ok(match parts.as_slice() {
            [] => Expr::Str(String::new()),
            [Expr::Str(s)] => Expr::Str(s.clone()),
            _ => js(JsOp::Concat, parts),
        })
    }

    fn array(&mut self, items: &[Item]) -> R<Expr> {
        let mut groups = Vec::new();
        let mut cur = Vec::new();
        for i in items {
            match i {
                Item::One(j) => cur.push(self.value(j)?),
                Item::Spread(j) => {
                    if !cur.is_empty() {
                        groups.push(Expr::Array(std::mem::take(&mut cur)));
                    }
                    groups.push(self.value(j)?);
                }
            }
        }
        if groups.is_empty() {
            return Ok(Expr::Array(cur));
        }
        if !cur.is_empty() {
            groups.push(Expr::Array(cur));
        }
        Ok(js(JsOp::Spread, groups))
    }

    fn object(&mut self, props: &[Prop]) -> R<Expr> {
        let mut groups = Vec::new();
        let mut cur = Vec::new();
        for p in props {
            let group = match p {
                Prop::Field(k, v) => {
                    cur.push((k.clone(), self.value(v)?));
                    continue;
                }
                Prop::Computed(k, v) => self.two(JsOp::Entry, k, v)?,
                Prop::Spread(v) => self.value(v)?,
            };
            if !cur.is_empty() {
                groups.push(Expr::Object(std::mem::take(&mut cur)));
            }
            groups.push(group);
        }
        if groups.is_empty() {
            return Ok(Expr::Object(cur));
        }
        if !cur.is_empty() {
            groups.push(Expr::Object(cur));
        }
        Ok(js(JsOp::Merge, groups))
    }

    fn member(&mut self, o: &Js, k: &str, span: Span) -> R<Expr> {
        if matches!(&*o.kind, Kind::Name(n) if n == "Math") {
            return match k {
                "PI" => Ok(Expr::Num(std::f64::consts::PI)),
                "E" => Ok(Expr::Num(std::f64::consts::E)),
                _ => no(span, format!("`Math.{k}` is not supported")),
            };
        }
        self.value(o).map(|o| {
            if k == "length" {
                js(JsOp::Call("length"), vec![o])
            } else {
                get(o, Expr::Str(k.to_string()))
            }
        })
    }

    fn call(&mut self, j: &Js, f: &Js, args: &[Js]) -> R<Expr> {
        let first = |l: &mut Self| match args.first() {
            Some(a) => l.value(a),
            None => Ok(Expr::Null),
        };
        match &*f.kind {
            Kind::Name(n) if !self.scope.iter().any(|(s, _)| s == n) => {
                if let Some(func) = self.funcs.get(n).cloned() {
                    return self.apply(n, &func, args, j.span);
                }
                let op = match n.as_str() {
                    "Number" => "Number",
                    "String" => "String",
                    "Boolean" => {
                        let v = first(self)?;
                        let not = Expr::Unary(UnOp::Not, Box::new(v));
                        return Ok(Expr::Unary(UnOp::Not, Box::new(not)));
                    }
                    "parseFloat" => "parseFloat",
                    "parseInt" => "parseInt",
                    "Array" => "blank",
                    "useMemo" => return self.memo(args, j.span),
                    "useState" => {
                        return no(j.span, "write `const [value, setValue] = useState(...)`")
                    }
                    _ if self.setters.contains_key(n) => {
                        return no(j.span, format!("`{n}` works only in an event handler"))
                    }
                    _ if !self.final_ => return Ok(Expr::Null),
                    _ => return no(j.span, format!("`{n}` is not one of your functions")),
                };
                Ok(js(JsOp::Call(op), vec![first(self)?]))
            }
            Kind::Member(o, m) => {
                if let Kind::Name(ns) = &*o.kind {
                    match (ns.as_str(), m.as_str()) {
                        ("Math", _) => {
                            const KNOWN: [&str; 12] = [
                                "round", "floor", "ceil", "abs", "min", "max", "pow", "sqrt",
                                "trunc", "sign", "hypot", "log10",
                            ];
                            let Some(m) = KNOWN.iter().find(|k| *k == m) else {
                                return no(j.span, format!("`Math.{m}` is not supported"));
                            };
                            return Ok(js(JsOp::Math(m), self.values(args)?));
                        }
                        ("Object", "keys") => {
                            return Ok(js(JsOp::Call("keys"), vec![first(self)?]))
                        }
                        ("Object", "values") => {
                            return Ok(js(JsOp::Call("values"), vec![first(self)?]))
                        }
                        ("Object", "entries") => {
                            return Ok(js(JsOp::Call("entries"), vec![first(self)?]))
                        }
                        ("Array", "from") => {
                            let items = js(JsOp::Call("from"), vec![first(self)?]);
                            return match args.get(1) {
                                Some(f) => self.iterate(Iter::Map, items, f),
                                None => Ok(items),
                            };
                        }
                        ("DIL" | "React", "useMemo") => return self.memo(args, j.span),
                        _ => {}
                    }
                }
                self.method(j, o, m, args)
            }
            _ => no(j.span, "this call is not supported"),
        }
    }

    fn memo(&mut self, args: &[Js], span: Span) -> R<Expr> {
        match args.first().and_then(arrow_of) {
            Some(f) => {
                let f = Rc::clone(f);
                self.block_value(&f.body, span)
            }
            None => no(span, "write `useMemo(() => ..., [])`"),
        }
    }

    /// One of the reply's own functions, copied in with its arguments.
    fn apply(&mut self, name: &str, f: &Func, args: &[Js], span: Span) -> R<Expr> {
        self.enter(name, span, |l| {
            let (mut lets, mut binds) = (Vec::new(), Vec::new());
            for (i, p) in f.params.iter().enumerate() {
                let v = match args.get(i) {
                    Some(a) => l.value(a)?,
                    None => Expr::Null,
                };
                let v = if trivial(&v) {
                    v
                } else {
                    let n = l.fresh("arg");
                    lets.push((n.clone(), v));
                    Expr::Ref(n)
                };
                bind(p, v, &mut binds);
            }
            let outer = std::mem::replace(&mut l.scope, binds);
            let r = l.block_value(&f.body, span);
            l.scope = outer;
            Ok(wrap(lets, r?))
        })
    }

    /// The body of a callback, with its parameters bound to `locals`.
    fn callback(&mut self, f: &Js, locals: &[&String]) -> R<Expr> {
        let refs: Vec<Expr> = locals.iter().map(|n| Expr::Ref((*n).clone())).collect();
        if let Kind::Name(n) = &*f.kind {
            let op = match n.as_str() {
                "Number" | "String" => Some(if n == "Number" { "Number" } else { "String" }),
                "Boolean" => return Ok(refs[0].clone()),
                _ => None,
            };
            if let Some(op) = op {
                return Ok(js(JsOp::Call(op), vec![refs[0].clone()]));
            }
        }
        let (func, name) = match (&*f.kind, arrow_of(f)) {
            (_, Some(func)) => (Rc::clone(func), None),
            (Kind::Name(n), _) if self.funcs.contains_key(n) => {
                (Rc::clone(&self.funcs[n]), Some(n.clone()))
            }
            _ => return no(f.span, "this must be a function: `x => ...`"),
        };
        let mut binds = Vec::new();
        for (p, r) in func.params.iter().zip(refs) {
            bind(p, r, &mut binds);
        }
        match name {
            Some(n) => self.enter(&n, f.span, |l| {
                let outer = std::mem::replace(&mut l.scope, binds);
                let r = l.block_value(&func.body, f.span);
                l.scope = outer;
                r
            }),
            None => {
                let kept = self.scope.len();
                self.scope.append(&mut binds);
                let r = self.block_value(&func.body, f.span);
                self.scope.truncate(kept);
                r
            }
        }
    }

    fn iterate(&mut self, kind: Iter, items: Expr, f: &Js) -> R<Expr> {
        let (item, index) = (self.fresh("item"), self.fresh("i"));
        let body = self.callback(f, &[&item, &index])?;
        Ok(js(JsOp::Iter(kind, item, index), vec![items, body]))
    }

    fn method(&mut self, j: &Js, o: &Js, m: &str, args: &[Js]) -> R<Expr> {
        let iter = match m {
            "map" => Some(Iter::Map),
            "filter" => Some(Iter::Filter),
            "some" => Some(Iter::Some),
            "every" => Some(Iter::Every),
            "find" => Some(Iter::Find),
            "findIndex" => Some(Iter::FindIndex),
            "flatMap" => Some(Iter::FlatMap),
            _ => None,
        };
        if let Some(kind) = iter {
            let items = self.value(o)?;
            let Some(f) = args.first() else {
                return no(j.span, format!("`.{m}` needs a function"));
            };
            return self.iterate(kind, items, f);
        }
        if m == "reduce" {
            let [f, init] = args else {
                return no(j.span, "`.reduce` needs a function and a start value");
            };
            let (items, init) = (self.value(o)?, self.value(init)?);
            let (acc, item, index) = (self.fresh("sum"), self.fresh("item"), self.fresh("i"));
            let body = self.callback(f, &[&acc, &item, &index])?;
            return Ok(js(JsOp::Reduce(acc, item, index), vec![items, init, body]));
        }
        if matches!(m, "sort" | "toSorted") && !args.is_empty() {
            let items = self.value(o)?;
            let (a, b) = (self.fresh("a"), self.fresh("b"));
            let body = self.callback(&args[0], &[&a, &b])?;
            return Ok(js(JsOp::SortBy(a, b), vec![items, body]));
        }
        let Some((_, op)) = super::METHODS.iter().find(|(n, _)| *n == m) else {
            return no(j.span, format!("`.{m}()` is not supported"));
        };
        let mut all = vec![self.value(o)?];
        all.append(&mut self.values(args)?);
        Ok(js(JsOp::Call(op), all))
    }
}

/// Gives a tag, perhaps only on a condition.
fn draws(j: &Js) -> bool {
    match &*j.kind {
        Kind::Markup(_) => true,
        Kind::Cond(_, a, b) => draws(a) || draws(b),
        Kind::Binary(Op::Bin(BinOp::And | BinOp::Or), _, b) => draws(b),
        _ => false,
    }
}

fn operation(op: Op, a: Expr, b: Expr) -> Expr {
    match op {
        // Two strings compare as text in JavaScript, as numbers in OpenUI.
        Op::Bin(op @ (BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge))
            if !matches!(a, Expr::Num(_)) && !matches!(b, Expr::Num(_)) =>
        {
            js(JsOp::Compare(op), vec![a, b])
        }
        Op::Bin(op) => bin(op, a, b),
        Op::Same => js(JsOp::Same, vec![a, b]),
        Op::NotSame => Expr::Unary(UnOp::Not, Box::new(js(JsOp::Same, vec![a, b]))),
        Op::Coalesce => js(JsOp::Coalesce, vec![a, b]),
        Op::Pow => js(JsOp::Math("pow"), vec![a, b]),
    }
}

fn bind(p: &Pattern, v: Expr, out: &mut Vec<(String, Bind)>) {
    match p {
        Pattern::Name(n) => out.push((n.clone(), Bind::Expr(v))),
        Pattern::Object(f) => f
            .iter()
            .for_each(|(k, p)| bind(p, get(v.clone(), Expr::Str(k.clone())), out)),
        Pattern::Array(f) => f.iter().enumerate().for_each(|(i, p)| {
            if let Some(p) = p {
                bind(p, get(v.clone(), Expr::Num(i as f64)), out);
            }
        }),
    }
}

fn place(i: usize, e: Expr) -> Vec<Expr> {
    let mut args = vec![Expr::Null; i];
    args.push(e);
    args
}

/// Whether a param can hold a `string` or an `array`.
pub fn takes(lib: &Library, schema: &Json, kind: &str) -> bool {
    match lib.slot(schema) {
        Slot::Any => true,
        Slot::Component | Slot::Action => false,
        Slot::Typed(s) => match s.get("anyOf").or_else(|| s.get("oneOf")) {
            Some(Json::Array(o)) => o.iter().any(|o| takes(lib, o, kind)),
            _ => s.get("type").and_then(Json::as_str) == Some(kind),
        },
    }
}
