//! The parse-time checks (sources `parser` in section 8.2) and reference walking.

use std::collections::{BTreeSet, VecDeque};

use serde_json::Value as Json;

use crate::error::OpenUIError;
use crate::jsx::JsOp;
use crate::library::{Library, Param, Slot};
use crate::parser::{Expr, BUILTIN_ACTIONS, BUILTIN_FUNCTIONS};

/// What an argument is known to be before evaluation.
#[derive(Debug, Clone)]
enum SVal {
    Null,
    Bool,
    Num(f64),
    Str(String),
    Array(Vec<Option<SVal>>),
    Object,
    Element,
    UnknownElement,
    Action,
    Reserved,
}

fn static_value(e: &Expr) -> Option<SVal> {
    Some(match e {
        Expr::Null => SVal::Null,
        Expr::Bool(_) => SVal::Bool,
        Expr::Num(n) => SVal::Num(*n),
        Expr::Str(s) => SVal::Str(s.clone()),
        Expr::Array(items) => SVal::Array(items.iter().map(static_value).collect()),
        Expr::Object(_) => SVal::Object,
        Expr::Actions(_) => SVal::Action,
        Expr::Query(_) | Expr::Mutation(_) => SVal::Reserved,
        _ => return None,
    })
}

pub struct Checker<'a> {
    lib: &'a Library,
    final_: bool,
    stmt: String,
    pub errors: Vec<OpenUIError>,
}

impl<'a> Checker<'a> {
    pub fn new(lib: &'a Library, final_: bool, stmt: &str) -> Self {
        Checker {
            lib,
            final_,
            stmt: stmt.to_string(),
            errors: Vec::new(),
        }
    }

    fn err(&mut self, code: &str, component: &str, path: Option<String>, message: String) {
        let mut e =
            OpenUIError::parser(code, Some(self.stmt.clone()), message).with_component(component);
        if let Some(p) = path {
            e = e.with_path(p);
        }
        let hint = self
            .lib
            .components
            .get(component)
            .or_else(|| self.lib.functions.get(component))
            .or_else(|| self.lib.actions.get(component))
            .map(Library::hint);
        if let Some(h) = hint {
            e = e.with_hint(h);
        }
        self.errors.push(e);
    }

    /// Walk an expression, reporting parse-time errors.
    pub fn walk(&mut self, e: &Expr) {
        match e {
            Expr::Comp(name, args) => self.component(name, args),
            Expr::Array(items) => {
                for it in items {
                    if matches!(it, Expr::Query(_) | Expr::Mutation(_)) {
                        self.inline_reserved();
                    }
                    self.walk(it);
                }
            }
            Expr::Call(name, args) => {
                let lib = self.lib;
                let n = name.as_str();
                if BUILTIN_FUNCTIONS.contains(&n) || BUILTIN_ACTIONS.contains(&n) {
                } else if let Some(f) = lib.functions.get(n).or_else(|| lib.actions.get(n)) {
                    // Literal argument checks for functions wait for the stream to end.
                    if self.final_ {
                        self.params(n, &f.params, args);
                    }
                } else {
                    let mut names: Vec<&str> = BUILTIN_FUNCTIONS.to_vec();
                    names.extend(BUILTIN_ACTIONS);
                    names.extend(lib.functions.keys().map(String::as_str));
                    names.extend(lib.actions.keys().map(String::as_str));
                    let e = OpenUIError::parser(
                        "unknown-function",
                        Some(self.stmt.clone()),
                        format!("@{n} is not a built-in, an action, or a library function"),
                    )
                    .with_hint(format!("Available: {}", names.join(", ")));
                    self.errors.push(e);
                }
                args.iter().for_each(|a| self.walk(a));
            }
            Expr::Actions(args) | Expr::Query(args) | Expr::Mutation(args) | Expr::Js(_, args) => {
                args.iter().for_each(|a| self.walk(a))
            }
            Expr::Object(entries) => entries.iter().for_each(|(_, v)| self.walk(v)),
            Expr::Assign(_, v) | Expr::Member(v, _) | Expr::Unary(_, v) => self.walk(v),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => {
                self.walk(a);
                self.walk(b);
            }
            Expr::Ternary(a, b, c) => {
                self.walk(a);
                self.walk(b);
                self.walk(c);
            }
            Expr::Null
            | Expr::Bool(_)
            | Expr::Num(_)
            | Expr::Str(_)
            | Expr::Ref(_)
            | Expr::State(_) => {}
        }
    }

    fn inline_reserved(&mut self) {
        self.errors.push(OpenUIError::parser(
            "inline-reserved",
            Some(self.stmt.clone()),
            "Query and Mutation are only valid as the whole right side of a statement",
        ));
    }

    fn component(&mut self, name: &str, args: &[Expr]) {
        let lib = self.lib;
        let Some(def) = lib.components.get(name) else {
            let names: Vec<&str> = lib.components.keys().map(String::as_str).collect();
            let e = OpenUIError::parser(
                "unknown-component",
                Some(self.stmt.clone()),
                format!("{name} is not in the library"),
            )
            .with_component(name)
            .with_hint(format!("Available: {}", names.join(", ")));
            self.errors.push(e);
            args.iter().for_each(|a| self.walk(a));
            return;
        };
        self.params(name, &def.params, args);
        // Direct Query/Mutation arguments were reported by `params`.
        for a in args.iter().take(def.params.len()) {
            if !matches!(a, Expr::Query(_) | Expr::Mutation(_)) {
                self.walk(a);
            }
        }
    }

    /// Positional arguments against params (components, functions, actions).
    fn params(&mut self, owner: &str, params: &[Param], args: &[Expr]) {
        if args.len() > params.len() {
            self.err(
                "excess-args",
                owner,
                None,
                format!(
                    "{owner} takes {} arguments, got {}",
                    params.len(),
                    args.len()
                ),
            );
        }
        for (i, p) in params.iter().enumerate() {
            let path = format!("/{}", p.name);
            let needed = p.required && p.default.is_none();
            match args.get(i) {
                None if needed => self.err(
                    "missing-required",
                    owner,
                    Some(path.clone()),
                    format!("missing required field \"{path}\""),
                ),
                None => {}
                Some(Expr::Null) if needed => self.err(
                    "null-required",
                    owner,
                    Some(path.clone()),
                    format!("required field \"{path}\" is null"),
                ),
                Some(Expr::Query(_) | Expr::Mutation(_)) => self.inline_reserved(),
                Some(a) => {
                    if let Some(sv) = SVal::of(self.lib, a) {
                        if !matches!(sv, SVal::Null) && !self.check(&sv, &p.schema, &path, owner) {
                            self.err(
                                "type-mismatch",
                                owner,
                                Some(path.clone()),
                                format!("\"{path}\" has the wrong type"),
                            );
                        }
                    }
                }
            }
        }
    }

    /// Mirrors `Evaluator::check` for literals. Item-level mismatches are reported here with
    /// their own path; the return value is whether the value as a whole fits.
    fn check(&mut self, sv: &SVal, schema: &Json, path: &str, owner: &str) -> bool {
        match self.lib.slot(schema) {
            Slot::Any | Slot::Action => true,
            Slot::Component => matches!(sv, SVal::Element | SVal::UnknownElement | SVal::Reserved),
            Slot::Typed(s) => self.check_typed(sv, s, path, owner),
        }
    }

    fn check_typed(&mut self, sv: &SVal, s: &Json, path: &str, owner: &str) -> bool {
        if matches!(sv, SVal::UnknownElement | SVal::Reserved) {
            return true; // reported as unknown-component or inline-reserved
        }
        if let Some(opts) = s
            .get("anyOf")
            .or_else(|| s.get("oneOf"))
            .and_then(Json::as_array)
        {
            let saved = self.errors.len();
            for o in opts {
                if self.check(sv, o, path, owner) {
                    return true;
                }
                self.errors.truncate(saved);
            }
            return false;
        }
        if let (Some(choices), true) = (s.get("enum").and_then(Json::as_array), self.final_) {
            let ok = match sv {
                SVal::Str(v) => choices.iter().any(|c| c.as_str() == Some(v)),
                SVal::Num(v) => choices.iter().any(|c| c.as_f64() == Some(*v)),
                SVal::Bool => choices.iter().any(Json::is_boolean),
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        match s.get("type").and_then(Json::as_str) {
            Some("string") => matches!(sv, SVal::Str(_)),
            Some("number") | Some("integer") => matches!(sv, SVal::Num(_)),
            Some("boolean") => matches!(sv, SVal::Bool),
            Some("object") => matches!(sv, SVal::Object),
            Some("null") => matches!(sv, SVal::Null),
            Some("array") => {
                let SVal::Array(items) = sv else { return false };
                if let Some(is) = s.get("items") {
                    for (i, it) in items.iter().enumerate() {
                        let Some(it) = it else { continue };
                        if matches!(it, SVal::Null | SVal::Reserved) {
                            continue;
                        }
                        let p = format!("{path}/{i}");
                        if !self.check(it, is, &p, owner) {
                            self.err(
                                "type-mismatch",
                                owner,
                                Some(p.clone()),
                                format!("\"{p}\" has the wrong type"),
                            );
                        }
                    }
                }
                true
            }
            _ => !matches!(sv, SVal::Element | SVal::Action) || s.get("type").is_none(),
        }
    }
}

/// Components are elements to the static check: known or unknown.
fn static_component(lib: &Library, e: &Expr) -> Option<SVal> {
    match e {
        Expr::Comp(n, _) => Some(if lib.components.contains_key(n) {
            SVal::Element
        } else {
            SVal::UnknownElement
        }),
        Expr::Call(n, _) if lib.is_action_name(n) => Some(SVal::Action),
        _ => None,
    }
}

impl SVal {
    fn of(lib: &Library, e: &Expr) -> Option<SVal> {
        match e {
            // Children are a list however many there are. What is not an element in them is
            // known only once they are evaluated.
            Expr::Array(items) | Expr::Js(JsOp::Children, items) => Some(SVal::Array(
                items.iter().map(|i| SVal::of(lib, i)).collect(),
            )),
            _ => static_component(lib, e).or_else(|| static_value(e)),
        }
    }
}

/// A literal: its type is known without evaluating it.
pub fn is_literal(lib: &Library, e: &Expr) -> bool {
    SVal::of(lib, e).is_some()
}

/// Names a statement refers to: bare references (minus `@Each` variables) and `$` names.
#[derive(Default)]
pub struct Refs {
    pub names: BTreeSet<String>,
    pub states: BTreeSet<String>,
}

pub fn refs(e: &Expr, out: &mut Refs) {
    walk_refs(e, &mut Vec::new(), out);
}

fn walk_refs(e: &Expr, locals: &mut Vec<String>, out: &mut Refs) {
    match e {
        Expr::Ref(n) => {
            // The locals of a JSX page are unique, so one is never a statement.
            if !n.contains('#') && !locals.iter().any(|l| l == n) {
                out.names.insert(n.clone());
            }
        }
        Expr::State(n) => {
            out.states.insert(n.clone());
        }
        Expr::Assign(n, v) => {
            out.states.insert(n.clone());
            walk_refs(v, locals, out);
        }
        Expr::Call(name, args) if name == "Each" => {
            if let Some(a) = args.first() {
                walk_refs(a, locals, out);
            }
            if let (Some(Expr::Str(var)), Some(t)) = (args.get(1), args.get(2)) {
                locals.push(var.clone());
                walk_refs(t, locals, out);
                locals.pop();
            } else {
                args.iter().skip(1).for_each(|a| walk_refs(a, locals, out));
            }
        }
        Expr::Comp(_, args)
        | Expr::Call(_, args)
        | Expr::Actions(args)
        | Expr::Query(args)
        | Expr::Mutation(args)
        | Expr::Array(args)
        | Expr::Js(_, args) => args.iter().for_each(|a| walk_refs(a, locals, out)),
        Expr::Object(entries) => entries.iter().for_each(|(_, v)| walk_refs(v, locals, out)),
        Expr::Member(v, _) | Expr::Unary(_, v) => walk_refs(v, locals, out),
        Expr::Index(a, b) | Expr::Binary(_, a, b) => {
            walk_refs(a, locals, out);
            walk_refs(b, locals, out);
        }
        Expr::Ternary(a, b, c) => {
            walk_refs(a, locals, out);
            walk_refs(b, locals, out);
            walk_refs(c, locals, out);
        }
        Expr::Null | Expr::Bool(_) | Expr::Num(_) | Expr::Str(_) => {}
    }
}

/// Breadth-first reachability over bare references. Returns the reached statement names and
/// the referenced names with no statement.
pub fn reach<'a>(
    roots: impl IntoIterator<Item = String>,
    lookup: impl Fn(&str) -> Option<&'a Expr>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut seen = BTreeSet::new();
    let mut missing = BTreeSet::new();
    let mut queue: VecDeque<String> = roots.into_iter().collect();
    while let Some(n) = queue.pop_front() {
        if seen.contains(&n) || missing.contains(&n) {
            continue;
        }
        let Some(expr) = lookup(&n) else {
            missing.insert(n);
            continue;
        };
        seen.insert(n);
        let mut r = Refs::default();
        refs(expr, &mut r);
        queue.extend(r.names);
    }
    (seen, missing)
}
