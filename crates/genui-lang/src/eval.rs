//! Evaluation (spec sections 2.3, 3, 6.3, 8.4). Pure: functions the library declares are
//! called through `Host`, and actions are returned as steps, never run here.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use indexmap::IndexMap;
use serde_json::{json, Value as Json};

use crate::analyze::is_literal;
use crate::document::{Document, Kind};
use crate::error::OpenUIError;
use crate::library::{Library, Param, Slot};
use crate::number::js_round;
use crate::parser::{BinOp, Expr, UnOp, BUILTIN_FUNCTIONS};
use crate::value::{num_json, string_cost, Element, Step, Value};
use crate::StateStore;

mod js;

/// Evaluation steps per render. A program that needs more renders nothing further and
/// reports `runtime-error`, instead of hanging the host.
pub const MAX_STEPS: u64 = 200_000;
/// Deepest nesting of evaluation, counted across statements: `a = Stack([b])`,
/// `b = Stack([c])` ... is one level per statement. Past it the value is null with a
/// `runtime-error`, so a long chain cannot overflow the host's stack.
pub const MAX_EVAL_DEPTH: u32 = 128;
/// Longest array evaluation may build (`@Each`, pluck, literals).
pub const MAX_ARRAY: usize = 10_000;
/// Longest string an expression may build. Concatenation past it is a runtime error.
pub const MAX_STRING_BYTES: usize = 1 << 20;

/// What the host supplies: implementations of the library's custom functions.
pub trait Host {
    fn call_function(&self, name: &str, args: &IndexMap<String, Value>) -> Result<Value, String> {
        let _ = args;
        Err(format!("no implementation for @{name}"))
    }

    /// Steps a call takes from the render's budget, on top of the size of its arguments and
    /// of its result. Needed where the work grows faster than those.
    fn cost(&self, name: &str, args: &IndexMap<String, Value>) -> u64 {
        let _ = (name, args);
        0
    }

    /// The page is about to be evaluated. It is evaluated again for a click, to find the
    /// action the pointer names, so a host whose functions use randomness must give the same
    /// values each time.
    fn begin_render(&self) {}

    /// The steps of an action are about to run: random values may change from here on.
    fn begin_steps(&self) {}
}

/// A host with no custom functions.
pub struct NoHost;
impl Host for NoHost {}

/// What the host's tools returned (sections 6.1, 6.2), keyed by statement name. A `Query`
/// reference reads its result here, else its defaults; a `Mutation` reference reads its
/// `{status, data, error}` here, else idle. Filled by the runtime (`runtime.rs`).
#[derive(Debug, Clone, Default)]
pub struct ToolResults {
    pub queries: IndexMap<String, Value>,
    pub mutations: IndexMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Render,
    /// State defaults at parse time (section 5.1): library functions, actions and query
    /// results read as null.
    Default,
}

pub struct Evaluator<'a> {
    doc: &'a Document,
    lib: &'a Library,
    state: &'a StateStore,
    tools: Option<&'a ToolResults>,
    host: &'a dyn Host,
    mode: Mode,
    stack: Vec<String>,
    locals: Vec<(String, Value)>,
    memo: HashMap<String, Value>,
    cycles: usize,
    steps: u64,
    limit_hit: bool,
    /// Limits already reported that do not halt evaluation (array and string size), so a
    /// loop that meets one 10,000 times adds one error, not 10,000.
    reported: Vec<&'static str>,
    /// Copies of the limit errors in `errors` (budget, depth, size), for
    /// `Document::initial_state_report`, which keeps nothing else from a default.
    limit_errors: Vec<OpenUIError>,
    depth: u32,
    /// Summarizing a `@Set` value: a `@Set` inside it shows null instead of recursing.
    in_set_value: bool,
    current: Option<String>,
    pub unresolved: BTreeSet<String>,
    pub errors: Vec<OpenUIError>,
}

impl<'a> Evaluator<'a> {
    pub fn new(
        doc: &'a Document,
        lib: &'a Library,
        state: &'a StateStore,
        host: &'a dyn Host,
        mode: Mode,
    ) -> Self {
        Evaluator {
            doc,
            lib,
            state,
            tools: None,
            host,
            mode,
            stack: Vec::new(),
            locals: Vec::new(),
            memo: HashMap::new(),
            cycles: 0,
            steps: 0,
            limit_hit: false,
            reported: Vec::new(),
            limit_errors: Vec::new(),
            depth: 0,
            in_set_value: false,
            current: None,
            unresolved: BTreeSet::new(),
            errors: Vec::new(),
        }
    }

    /// Start with `steps` already spent: several evaluators that make up one render (the
    /// state defaults) share one budget.
    pub fn with_steps_spent(mut self, steps: u64) -> Self {
        self.steps = steps;
        self
    }

    /// Read query results and mutation status from `tools` instead of the declared defaults.
    pub fn with_tools(mut self, tools: &'a ToolResults) -> Self {
        self.tools = Some(tools);
        self
    }

    pub fn steps_spent(&self) -> u64 {
        self.steps
    }

    /// A limit stopped this evaluation.
    pub fn limit_hit(&self) -> bool {
        self.limit_hit
    }

    /// The limit errors this evaluation met, in order.
    pub fn limit_errors(&self) -> &[OpenUIError] {
        &self.limit_errors
    }

    fn tick(&mut self) -> bool {
        self.charge(1)
    }

    /// Spend `n` steps from the render's budget.
    fn charge(&mut self, n: u64) -> bool {
        self.steps = self.steps.saturating_add(n);
        if self.steps <= MAX_STEPS {
            return true;
        }
        self.stop(format!("evaluation stopped after {MAX_STEPS} steps"));
        false
    }

    /// A limit was hit: report it once, and stop `@Each` loops.
    fn stop(&mut self, message: String) {
        if !self.limit_hit {
            self.limit_hit = true;
            let e = OpenUIError::runtime("runtime-error", self.current.clone(), message);
            self.limit_errors.push(e.clone());
            self.errors.push(e);
        }
    }

    /// A size limit that leaves the rest of the evaluation running: reported once per kind.
    fn size_limit(&mut self, kind: &'static str, message: String) {
        if !self.reported.contains(&kind) {
            self.reported.push(kind);
            let e = OpenUIError::runtime("runtime-error", self.current.clone(), message);
            self.limit_errors.push(e.clone());
            self.errors.push(e);
        }
    }

    /// Evaluate a statement by name with cycle detection. `resolved` is false for a missing
    /// statement or one that closes a cycle.
    pub fn eval_ref(&mut self, name: &str) -> (Value, bool) {
        if let Some(i) = self.locals.iter().rposition(|(n, _)| n == name) {
            return (self.copied(|ev| &ev.locals[i].1), true);
        }
        let Some(stmt) = self.doc.get(name) else {
            self.unresolved.insert(name.to_string());
            return (Value::Null, false);
        };
        match stmt.kind {
            Kind::Query => {
                if self.mode == Mode::Default {
                    return (Value::Null, true);
                }
                // A host's result enters like a state value: each read costs its size.
                if self.tools.is_some_and(|t| t.queries.contains_key(name)) {
                    return (self.copied(|ev| &ev.tools.unwrap().queries[name]), true);
                }
                let defaults = match &stmt.expr {
                    Expr::Query(args) => args.get(2).cloned(),
                    _ => None,
                };
                let v = match defaults {
                    Some(d) => self.in_statement(name, |ev| ev.val(&d)),
                    None => Value::Null,
                };
                (v, true)
            }
            Kind::Mutation => {
                if self.mode == Mode::Default {
                    return (Value::Null, true);
                }
                if self.tools.is_some_and(|t| t.mutations.contains_key(name)) {
                    return (self.copied(|ev| &ev.tools.unwrap().mutations[name]), true);
                }
                let mut m = IndexMap::new();
                m.insert("status".into(), Value::Str("idle".into()));
                m.insert("data".into(), Value::Null);
                m.insert("error".into(), Value::Null);
                (Value::Object(m), true)
            }
            // `$name` statements are read through the state store, never by a bare name.
            Kind::State => (Value::Null, true),
            Kind::Value => {
                if self.stack.iter().any(|n| n == name) {
                    self.unresolved.insert(name.to_string());
                    self.cycles += 1;
                    return (Value::Null, false);
                }
                if self.memo.contains_key(name) {
                    return (self.copied(|ev| &ev.memo[name]), true);
                }
                let expr = stmt.expr.clone();
                let before = self.cycles;
                let v = self.in_statement(name, |ev| ev.eval(&expr));
                // A value that met a cycle depends on where it was reached from.
                if self.cycles == before {
                    self.memo.insert(name.to_string(), v.clone());
                }
                (v, true)
            }
        }
    }

    /// A reused value costs its size: past the budget it reads as null.
    /// Sized before cloning, so a huge value is never copied.
    fn copied(&mut self, get: impl Fn(&Self) -> &Value) -> Value {
        let left = MAX_STEPS.saturating_sub(self.steps);
        let size = get(self).size_capped(left);
        if self.charge(size) {
            get(self).clone()
        } else {
            Value::Null
        }
    }

    fn in_statement<T>(&mut self, name: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        self.stack.push(name.to_string());
        // `@Each` variables are lexical: a referenced statement does not see them.
        let saved = std::mem::take(&mut self.locals);
        let prev = self.current.replace(name.to_string());
        let out = f(self);
        self.current = prev;
        self.locals = saved;
        self.stack.pop();
        out
    }

    /// Evaluate in a computed context: `Dropped` reads as null.
    pub fn val(&mut self, e: &Expr) -> Value {
        match self.eval(e) {
            Value::Dropped => Value::Null,
            v => v,
        }
    }

    pub fn eval(&mut self, e: &Expr) -> Value {
        if self.depth >= MAX_EVAL_DEPTH {
            self.stop(format!(
                "evaluation nested deeper than {MAX_EVAL_DEPTH} levels"
            ));
            return Value::Null;
        }
        self.depth += 1;
        let v = self.eval_inner(e);
        self.depth -= 1;
        v
    }

    fn eval_inner(&mut self, e: &Expr) -> Value {
        if !self.tick() {
            return Value::Null;
        }
        match e {
            Expr::Null => Value::Null,
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Num(n) => Value::Num(*n),
            // A literal inside `@Each` is copied once per item, so its length is charged.
            Expr::Str(s) => {
                if self.charge(string_cost(s.len())) {
                    Value::Str(s.clone())
                } else {
                    Value::Null
                }
            }
            Expr::Array(items) => Value::Array(self.array(items)),
            Expr::Object(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), self.val(v)))
                    .collect(),
            ),
            Expr::Ref(n) => self.eval_ref(n).0,
            // A state value is reused like a statement's, so a read costs its size.
            Expr::State(n) => match self.state.get(n) {
                Some(_) => self.copied(|ev| &ev.state[n.as_str()]),
                None => Value::Null,
            },
            Expr::Assign(_, v) => self.val(v),
            Expr::Comp(name, args) => self.component(name, args),
            Expr::Call(name, args) => self.call(name, args),
            Expr::Actions(args) => {
                if self.mode == Mode::Default {
                    return Value::Null;
                }
                let mut steps = Vec::new();
                for a in args {
                    let v = self.val(a);
                    collect_steps(v, &mut steps);
                }
                Value::Action(steps)
            }
            Expr::Query(_) | Expr::Mutation(_) => Value::Dropped,
            Expr::Member(o, f) => self.val(o).member(f),
            Expr::Index(o, i) => {
                let o = self.val(o);
                let i = self.val(i);
                o.index(&i)
            }
            Expr::Unary(UnOp::Not, x) => Value::Bool(!self.val(x).truthy()),
            Expr::Unary(UnOp::Neg, x) => Value::Num(-self.val(x).to_number()),
            Expr::Binary(op, l, r) => self.binary(*op, l, r),
            Expr::Ternary(c, a, b) => {
                if self.val(c).truthy() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Js(op, args) => self.js(op, args),
        }
    }

    /// Unresolved references and dropped values are left out of arrays (sections 2.3, 8.4).
    fn array(&mut self, items: &[Expr]) -> Vec<Value> {
        let mut out = Vec::with_capacity(items.len().min(MAX_ARRAY));
        for item in items {
            let v = match item {
                Expr::Ref(n) => match self.eval_ref(n) {
                    (_, false) => continue,
                    (v, true) => v,
                },
                e => self.eval(e),
            };
            if matches!(v, Value::Dropped) {
                continue;
            }
            if out.len() >= MAX_ARRAY {
                self.size_limit(
                    "array",
                    format!("an array passed {MAX_ARRAY} items; the rest is left out"),
                );
                break;
            }
            out.push(v);
        }
        out
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Value {
        match op {
            BinOp::Or => {
                let a = self.val(l);
                return if a.truthy() { a } else { self.val(r) };
            }
            BinOp::And => {
                let a = self.val(l);
                return if a.truthy() { self.val(r) } else { a };
            }
            _ => {}
        }
        let a = self.val(l);
        let b = self.val(r);
        let num = |n: f64| Value::Num(if n.is_nan() { 0.0 } else { n });
        match op {
            BinOp::Add => {
                if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
                    let s = |v: &Value| {
                        if v.is_nullish() {
                            String::new()
                        } else {
                            v.to_js_string()
                        }
                    };
                    let (a, b) = (s(&a), s(&b));
                    let len = a.len() + b.len();
                    if len > MAX_STRING_BYTES {
                        self.size_limit(
                            "string",
                            format!("a string grew past {MAX_STRING_BYTES} bytes"),
                        );
                        return Value::Null;
                    }
                    if !self.charge(string_cost(len)) {
                        return Value::Null;
                    }
                    Value::Str(a + &b)
                } else {
                    num(a.to_number() + b.to_number())
                }
            }
            BinOp::Sub => num(a.to_number() - b.to_number()),
            BinOp::Mul => num(a.to_number() * b.to_number()),
            BinOp::Div | BinOp::Rem => {
                let d = b.to_number();
                if d == 0.0 {
                    return Value::Num(0.0);
                }
                let n = a.to_number();
                num(if op == BinOp::Div { n / d } else { n % d })
            }
            BinOp::Eq => Value::Bool(a.loose_eq(&b)),
            BinOp::Ne => Value::Bool(!a.loose_eq(&b)),
            BinOp::Gt => Value::Bool(a.to_number() > b.to_number()),
            BinOp::Lt => Value::Bool(a.to_number() < b.to_number()),
            BinOp::Ge => Value::Bool(a.to_number() >= b.to_number()),
            BinOp::Le => Value::Bool(a.to_number() <= b.to_number()),
            BinOp::Or | BinOp::And => unreachable!("handled above"),
        }
    }

    fn component(&mut self, name: &str, args: &[Expr]) -> Value {
        let lib = self.lib;
        let Some(def) = lib.components.get(name) else {
            return Value::Dropped;
        };
        let mut props = IndexMap::new();
        for (i, p) in def.params.iter().enumerate() {
            let v = match args.get(i) {
                None => None,
                Some(Expr::State(n)) if p.bindable => Some(Value::Binding(n.clone())),
                Some(e) => match self.eval(e) {
                    Value::Null | Value::Dropped => None,
                    v => Some(v),
                },
            };
            let had_value = v.is_some();
            let checked = v.and_then(|v| self.check(v, &p.schema));
            // A literal of the wrong type was reported by the analyzer; anything computed
            // is reported here, so a dropped prop or component always leaves an error.
            if had_value && checked.is_none() && args.get(i).is_some_and(|e| !is_literal(lib, e)) {
                self.type_mismatch(name, &p.name);
            }
            match checked.or_else(|| p.default.as_ref().map(Value::from_json)) {
                Some(v) => {
                    props.insert(p.name.clone(), v);
                }
                None if p.required => return Value::Dropped,
                None => {}
            }
        }
        Value::Element(Box::new(Element {
            type_name: name.to_string(),
            props,
        }))
    }

    /// Recovery for one value against a prop or param schema: `None` when it does not fit.
    pub fn check(&self, v: Value, schema: &Json) -> Option<Value> {
        match self.lib.slot(schema) {
            Slot::Any | Slot::Action => Some(v),
            Slot::Component => matches!(v, Value::Element(_)).then_some(v),
            Slot::Typed(s) => self.check_typed(v, s),
        }
    }

    fn check_typed(&self, v: Value, s: &Json) -> Option<Value> {
        // A binding exists only for a prop the library declared bindable, and the schema
        // describes the bound value, which the host reads from the state store (and must
        // check itself: `set_state` does not). So the binding fits whatever the type.
        if matches!(v, Value::Binding(_)) {
            return Some(v);
        }
        if let Some(opts) = s
            .get("anyOf")
            .or_else(|| s.get("oneOf"))
            .and_then(Json::as_array)
        {
            return opts.iter().find_map(|o| self.check(v.clone(), o));
        }
        // Enum checks wait for the stream to end (section 8.2).
        if let (Some(choices), true) = (s.get("enum").and_then(Json::as_array), self.doc.final_) {
            if !choices
                .iter()
                .any(|c| Value::from_json(c).loose_eq(&v) && same_kind(c, &v))
            {
                return None;
            }
        }
        match s.get("type").and_then(Json::as_str) {
            Some("string") => matches!(v, Value::Str(_)).then_some(v),
            Some("number") | Some("integer") => matches!(v, Value::Num(_)).then_some(v),
            Some("boolean") => matches!(v, Value::Bool(_)).then_some(v),
            Some("object") => matches!(v, Value::Object(_)).then_some(v),
            Some("null") => matches!(v, Value::Null).then_some(v),
            Some("array") => {
                let Value::Array(items) = v else { return None };
                let item_schema = s.get("items");
                let kept = items
                    .into_iter()
                    .filter_map(|it| match (&it, item_schema) {
                        (Value::Null, _) | (_, None) => Some(it),
                        (_, Some(is)) => self.check(it, is),
                    })
                    .collect();
                Some(Value::Array(kept))
            }
            _ => Some(v),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Value {
        if BUILTIN_FUNCTIONS.contains(&name) {
            return self.builtin(name, args);
        }
        if matches!(name, "Set" | "Reset" | "Run" | "ToAssistant" | "OpenUrl") {
            if self.mode == Mode::Default {
                return Value::Null;
            }
            return Value::Action(self.builtin_action(name, args).into_iter().collect());
        }
        let lib = self.lib;
        if let Some(f) = lib.functions.get(name) {
            if self.mode == Mode::Default {
                return Value::Null;
            }
            let Some(params) = self.bind_params(&f.params, args) else {
                return Value::Null;
            };
            if !self.charge(self.host.cost(name, &params)) {
                return Value::Null;
            }
            return match self.host.call_function(name, &params) {
                // The host's value enters the tree like any other: it costs its size.
                Ok(v) if !self.charge(v.size_capped(MAX_STEPS)) => Value::Null,
                Ok(v) => match &f.returns {
                    Some(r) => self.check(v, r).unwrap_or_else(|| {
                        self.runtime_error(format!(
                            "@{name} returned a value that does not match `returns`"
                        ));
                        Value::Null
                    }),
                    None => v,
                },
                Err(e) => {
                    self.runtime_error(format!("@{name} failed: {e}"));
                    Value::Null
                }
            };
        }
        if let Some(a) = lib.actions.get(name) {
            if self.mode == Mode::Default {
                return Value::Null;
            }
            // Any invalid argument makes a custom action do nothing (section 6.3).
            let steps = match self.bind_params(&a.params, args) {
                Some(params) if self.all_valid(&a.params, args) => {
                    vec![Step::Custom {
                        name: name.to_string(),
                        params,
                    }]
                }
                _ => Vec::new(),
            };
            return Value::Action(steps);
        }
        // `unknown-function` is reported by the static pass.
        Value::Null
    }

    /// Map arguments to params by position (section 3.6). `None` when a required argument is
    /// null or invalid: the call is null.
    fn bind_params(&mut self, params: &[Param], args: &[Expr]) -> Option<IndexMap<String, Value>> {
        let mut out = IndexMap::new();
        for (i, p) in params.iter().enumerate() {
            let v = args.get(i).map(|e| self.val(e)).filter(|v| !v.is_nullish());
            let literal = args
                .get(i)
                .is_some_and(|e| crate::analyze::is_literal(self.lib, e));
            let checked = match v {
                Some(v) => match self.check(v, &p.schema) {
                    Some(ok) => Some(ok),
                    None => {
                        // Literals are reported by the static pass.
                        if !literal && self.doc.final_ {
                            self.runtime_error(format!("argument `{}` has the wrong type", p.name));
                        }
                        None
                    }
                },
                None => None,
            };
            match checked.or_else(|| p.default.as_ref().map(Value::from_json)) {
                Some(v) => {
                    out.insert(p.name.clone(), v);
                }
                None if p.required => return None,
                None => {}
            }
        }
        Some(out)
    }

    fn all_valid(&mut self, params: &[Param], args: &[Expr]) -> bool {
        params.iter().enumerate().all(|(i, p)| match args.get(i) {
            None => true,
            Some(e) => {
                let v = self.val(e);
                v.is_nullish() || self.check(v, &p.schema).is_some()
            }
        })
    }

    /// A computed value that does not fit its prop: the prop falls back to its default or,
    /// when required, the component is dropped. Final renders only, once per prop.
    fn type_mismatch(&mut self, component: &str, prop: &str) {
        if self.doc.final_ {
            let path = format!("/{prop}");
            let err = OpenUIError::runtime(
                "type-mismatch",
                self.current.clone(),
                format!("\"{path}\" has the wrong type"),
            )
            .with_component(component)
            .with_path(path);
            if !self.errors.iter().any(|e| e.same(&err)) {
                self.errors.push(err);
            }
        }
    }

    fn runtime_error(&mut self, message: String) {
        if self.doc.final_ {
            let err = OpenUIError::runtime("runtime-error", self.current.clone(), message);
            if !self.errors.iter().any(|e| e.same(&err)) {
                self.errors.push(err);
            }
        }
    }

    /// `@Set`, `@Reset` and `@Run` name their targets; invalid ones are skipped.
    fn builtin_action(&mut self, name: &str, args: &[Expr]) -> Option<Step> {
        match name {
            "ToAssistant" => {
                let message = self.val(args.first()?);
                let context = args.get(1).map(|c| self.val(c)).filter(|c| !c.is_nullish());
                Some(Step::ToAssistant { message, context })
            }
            "OpenUrl" => Some(Step::OpenUrl {
                url: self.val(args.first()?),
            }),
            "Set" => match args.first()? {
                Expr::State(t) => {
                    // The step keeps a copy of the loop variables, which costs their size.
                    let size = locals_size(&self.locals, MAX_STEPS.saturating_sub(self.steps));
                    if !self.charge(size) {
                        return None;
                    }
                    Some(Step::Set {
                        target: t.clone(),
                        value: args.get(1).cloned().unwrap_or(Expr::Null),
                        locals: self.locals.clone(),
                    })
                }
                _ => None,
            },
            "Reset" => {
                let targets: Vec<String> = args
                    .iter()
                    .filter_map(|a| match a {
                        Expr::State(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect();
                (!targets.is_empty()).then_some(Step::Reset { targets })
            }
            "Run" => match args.first()? {
                Expr::Ref(t) => Some(Step::Run { target: t.clone() }),
                _ => None,
            },
            _ => None,
        }
    }

    fn builtin(&mut self, name: &str, args: &[Expr]) -> Value {
        if name == "Each" {
            return self.each(args);
        }
        let vals: Vec<Value> = args.iter().map(|a| self.val(a)).collect();
        let arg = |i: usize| vals.get(i).cloned().unwrap_or(Value::Null);
        let nums = |v: &Value| -> Option<Vec<f64>> {
            match v {
                Value::Array(a) => Some(a.iter().map(Value::to_number).collect()),
                _ => None,
            }
        };
        match name {
            "Count" => Value::Num(match arg(0) {
                Value::Array(a) => a.len() as f64,
                _ => 0.0,
            }),
            "First" | "Last" => match arg(0) {
                Value::Array(a) => {
                    let e = if name == "First" { a.first() } else { a.last() };
                    e.cloned().unwrap_or(Value::Null)
                }
                _ => Value::Null,
            },
            "Sum" => Value::Num(nums(&arg(0)).map_or(0.0, |n| n.iter().sum())),
            "Avg" => Value::Num(match nums(&arg(0)) {
                Some(n) if !n.is_empty() => n.iter().sum::<f64>() / n.len() as f64,
                _ => 0.0,
            }),
            "Min" | "Max" => Value::Num(match nums(&arg(0)) {
                Some(n) if !n.is_empty() => {
                    let f = if name == "Min" { f64::min } else { f64::max };
                    n.into_iter().reduce(f).unwrap_or(0.0)
                }
                _ => 0.0,
            }),
            "Filter" => filter(&arg(0), &arg(1), &arg(2), &arg(3), args.len() > 2),
            "Sort" => self.sort(arg(0), &arg(1), &arg(2)),
            "Round" => {
                let d = arg(1).to_number().clamp(0.0, 100.0) as i32;
                let p = 10f64.powi(d);
                map_num(&arg(0), &|x| js_round(x * p) / p)
            }
            "Abs" => map_num(&arg(0), &f64::abs),
            "Floor" => map_num(&arg(0), &f64::floor),
            "Ceil" => map_num(&arg(0), &f64::ceil),
            _ => Value::Null,
        }
    }

    /// Section 3.5: the template runs once per element with the loop variable bound.
    fn each(&mut self, args: &[Expr]) -> Value {
        let (Some(arr), Some(var), Some(template)) = (args.first(), args.get(1), args.get(2))
        else {
            return Value::Array(Vec::new());
        };
        let Value::Array(items) = self.val(arr) else {
            return Value::Array(Vec::new());
        };
        let var = self.val(var).to_js_string();
        if items.len() > MAX_ARRAY {
            self.size_limit(
                "array",
                format!("@Each over more than {MAX_ARRAY} items; the rest is left out"),
            );
        }
        let mut out = Vec::new();
        for item in items.into_iter().take(MAX_ARRAY) {
            self.locals.push((var.clone(), item));
            let v = self.eval(template);
            self.locals.pop();
            if !matches!(v, Value::Dropped) {
                out.push(v);
            }
            if self.limit_hit {
                break;
            }
        }
        Value::Array(out)
    }

    /// The canonical summary of Appendix B: the wire format hosts render from.
    pub fn summarize(&mut self, v: &Value) -> Json {
        match v {
            Value::Null | Value::Dropped => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Num(n) => num_json(*n),
            Value::Str(s) => Json::String(s.clone()),
            Value::Array(a) => Json::Array(a.iter().map(|x| self.summarize(x)).collect()),
            Value::Object(m) => Json::Object(
                m.iter()
                    .map(|(k, x)| (k.clone(), self.summarize(x)))
                    .collect(),
            ),
            Value::Binding(n) => json!({ "$binding": n }),
            Value::Element(e) => {
                let mut props = serde_json::Map::new();
                for (k, x) in &e.props {
                    let s = self.summarize(x);
                    if !s.is_null() {
                        props.insert(k.clone(), s);
                    }
                }
                obj([
                    ("type", Json::String(e.type_name.clone())),
                    ("props", Json::Object(props)),
                ])
            }
            Value::Action(steps) => {
                let actions: Vec<Json> = steps.iter().map(|s| self.summarize_step(s)).collect();
                obj([("actions", Json::Array(actions))])
            }
        }
    }

    fn summarize_step(&mut self, s: &Step) -> Json {
        match s {
            Step::ToAssistant { message, context } => {
                let mut args = vec![self.summarize(message)];
                if let Some(c) = context {
                    args.push(self.summarize(c));
                }
                step_json("ToAssistant", args)
            }
            Step::OpenUrl { url } => {
                let u = self.summarize(url);
                step_json("OpenUrl", vec![u])
            }
            Step::Set {
                target,
                value,
                locals,
            } => {
                // The value is evaluated now for the summary; one that holds this action
                // again (a button whose @Set reads `root`) would recurse without end.
                let v = if self.in_set_value {
                    Json::Null
                } else {
                    self.in_set_value = true;
                    let v = self.set_value(value, locals);
                    let v = self.summarize(&v);
                    self.in_set_value = false;
                    v
                };
                step_json("Set", vec![Json::String(target.clone()), v])
            }
            Step::Reset { targets } => {
                step_json("Reset", targets.iter().cloned().map(Json::String).collect())
            }
            Step::Run { target } => step_json("Run", vec![Json::String(target.clone())]),
            Step::Custom { name, params } => {
                let order: Vec<String> = self
                    .lib
                    .actions
                    .get(name)
                    .map(|a| a.params.iter().map(|p| p.name.clone()).collect())
                    .unwrap_or_else(|| params.keys().cloned().collect());
                let args: Vec<Json> = order
                    .iter()
                    .map(|k| params.get(k).map_or(Json::Null, |v| self.summarize(v)))
                    .collect();
                step_json(name, args)
            }
        }
    }

    /// `@Sort`. Each item's key is built once. An item costs one step plus its key's length
    /// cost times about log2(n), the comparisons it takes part in; short keys cost one step,
    /// so sorting 10,000 short rows stays well inside the budget.
    fn sort(&mut self, arr: Value, field: &Value, dir: &Value) -> Value {
        let Value::Array(items) = arr else {
            return arr;
        };
        let field = if field.is_nullish() {
            String::new()
        } else {
            field.to_js_string()
        };
        let desc = matches!(dir, Value::Str(s) if s == "desc");
        let rounds = u64::from(usize::BITS - items.len().leading_zeros()) + 1;
        let mut keyed = Vec::with_capacity(items.len());
        for item in items {
            let k = item.path(&field);
            let text = if k.is_nullish() {
                String::new()
            } else {
                k.to_js_string()
            };
            if !self.charge(1 + string_cost(text.len()).saturating_mul(rounds)) {
                return Value::Null;
            }
            keyed.push((numeric_key(&k), crate::collate::SortKey::new(&text), item));
        }
        let sorted = merge_sort_by(keyed, &mut |a, b| {
            let o = match (a.0, b.0) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
                _ => a.1.cmp(&b.1),
            };
            if desc {
                o.reverse()
            } else {
                o
            }
        });
        Value::Array(sorted.into_iter().map(|(_, _, item)| item).collect())
    }

    /// The value a `@Set` writes, evaluated now with its captured loop variables.
    pub fn set_value(&mut self, value: &Expr, locals: &[(String, Value)]) -> Value {
        let size = locals_size(locals, MAX_STEPS.saturating_sub(self.steps));
        if !self.charge(size) {
            return Value::Null;
        }
        let saved = std::mem::replace(&mut self.locals, locals.to_vec());
        let v = self.val(value);
        self.locals = saved;
        v
    }
}

/// What copying `@Each` loop variables costs, counted up to `cap`.
fn locals_size(locals: &[(String, Value)], cap: u64) -> u64 {
    let mut n = 0u64;
    for (_, v) in locals {
        n = n.saturating_add(v.size_capped(cap.saturating_sub(n)));
        if n > cap {
            break;
        }
    }
    n
}

/// Builds summary objects directly: `json!` with an expression argument serializes it again,
/// which is quadratic in tree depth.
fn obj<const N: usize>(pairs: [(&str, Json); N]) -> Json {
    Json::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn step_json(action: &str, args: Vec<Json>) -> Json {
    obj([
        ("action", Json::String(action.to_string())),
        ("args", Json::Array(args)),
    ])
}

fn collect_steps(v: Value, out: &mut Vec<Step>) {
    match v {
        Value::Action(s) => out.extend(s),
        Value::Array(items) => items.into_iter().for_each(|i| collect_steps(i, out)),
        _ => {}
    }
}

fn same_kind(c: &Json, v: &Value) -> bool {
    matches!(
        (c, v),
        (Json::String(_), Value::Str(_))
            | (Json::Number(_), Value::Num(_))
            | (Json::Bool(_), Value::Bool(_))
            | (Json::Null, Value::Null)
    )
}

fn map_num(v: &Value, f: &dyn Fn(f64) -> f64) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| map_num(x, f)).collect()),
        x => {
            let n = f(x.to_number());
            Value::Num(if n.is_nan() { 0.0 } else { n })
        }
    }
}

fn filter(arr: &Value, field: &Value, op: &Value, value: &Value, has_op: bool) -> Value {
    let Value::Array(items) = arr else {
        return Value::Array(Vec::new());
    };
    let field = if field.is_nullish() {
        String::new()
    } else {
        field.to_js_string()
    };
    let op = if has_op && !op.is_nullish() {
        op.to_js_string()
    } else {
        "==".into()
    };
    // Built once, not once per item.
    let needle = value.to_js_string();
    let keep = |e: &Value| {
        let x = e.path(&field);
        match op.as_str() {
            "==" => x.loose_eq(value),
            "!=" => !x.loose_eq(value),
            ">" => x.to_number() > value.to_number(),
            "<" => x.to_number() < value.to_number(),
            ">=" => x.to_number() >= value.to_number(),
            "<=" => x.to_number() <= value.to_number(),
            "contains" => {
                let hay = if x.is_nullish() {
                    String::new()
                } else {
                    x.to_js_string()
                };
                hay.contains(&needle)
            }
            _ => false,
        }
    };
    Value::Array(items.iter().filter(|e| keep(e)).cloned().collect())
}

/// Stable merge sort that never panics, whatever `cmp` answers. `slice::sort_by` may panic
/// when the order is not total, and `@Sort`'s order is not: numbers compare as numbers
/// and everything else as text, so "2" < "10" < "1a" < "2".
fn merge_sort_by<T>(v: Vec<T>, cmp: &mut impl FnMut(&T, &T) -> Ordering) -> Vec<T> {
    if v.len() <= 1 {
        return v;
    }
    let mut left = v;
    let right = left.split_off(left.len() / 2);
    let (left, right) = (merge_sort_by(left, cmp), merge_sort_by(right, cmp));
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut l, mut r) = (left.into_iter().peekable(), right.into_iter().peekable());
    while let (Some(a), Some(b)) = (l.peek(), r.peek()) {
        // Equal items keep their order: the left one goes first.
        let next = if cmp(b, a) == Ordering::Less {
            r.next()
        } else {
            l.next()
        };
        out.extend(next);
    }
    out.extend(l);
    out.extend(r);
    out
}

fn numeric_key(v: &Value) -> Option<f64> {
    match v {
        Value::Num(n) => Some(*n),
        Value::Str(s) if !s.trim().is_empty() => {
            let n = crate::number::string_to_number(s);
            (!n.is_nan()).then_some(n)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::{Document, Library, NoHost, Rendered};

    /// `value` is bindable and typed `number`; `mode` is bindable and an enum.
    const LIB: &str = r#"{"root":"Card","components":{
        "Card":{"signature":"Card(title: string, children: any[])"},
        "Slider":{"signature":"Slider(label: string, value: $binding<number>, hint?: string)"},
        "Mode":{"signature":"Mode(value: $binding<\"a\" | \"b\">)"},
        "Text":{"signature":"Text(text: string)"}},
      "schema":{"$defs":{
        "Card":{"type":"object","properties":{"title":{"type":"string"},"children":{"type":"array"}},"required":["title","children"]},
        "Slider":{"type":"object","properties":{"label":{"type":"string"},"value":{"type":"number"},"hint":{"type":"string","default":"none"}},"required":["label","value"]},
        "Mode":{"type":"object","properties":{"value":{"type":"string","enum":["a","b"]}},"required":["value"]},
        "Text":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}}}}"#;

    fn render(src: &str, final_: bool) -> Rendered {
        let lib = Library::from_json(LIB).unwrap();
        let doc = Document::parse(src, &lib, final_);
        let (state, _) = doc.initial_state_report(&lib, &NoHost);
        doc.render(&lib, &state, &NoHost)
    }

    fn json(r: &Rendered) -> serde_json::Value {
        serde_json::to_value(r).unwrap()
    }

    #[test]
    fn a_binding_fits_a_typed_slot() {
        let r = render(
            "root = Card(\"T\", [s, m])\n$v = 3\n$m = \"a\"\ns = Slider(\"V\", $v)\nm = Mode($m)",
            true,
        );
        let j = json(&r);
        assert_eq!(j["errors"], serde_json::json!([]), "{j}");
        let kids = &j["root"]["props"]["children"];
        assert_eq!(
            kids[0]["props"]["value"],
            serde_json::json!({"$binding": "$v"})
        );
        assert_eq!(
            kids[1]["props"]["value"],
            serde_json::json!({"$binding": "$m"})
        );
    }

    #[test]
    fn a_computed_value_of_the_wrong_type_is_reported_not_silently_dropped() {
        let r = render(
            "root = Card(\"T\", [s, t])\n$n = \"x\"\ns = Slider(\"V\", \"a\" + $n)\nt = Text(\"kept\")",
            true,
        );
        let j = json(&r);
        assert_eq!(j["root"]["props"]["children"].as_array().unwrap().len(), 1);
        let e = &j["errors"][0];
        assert_eq!(
            (e["source"].as_str(), e["code"].as_str()),
            (Some("runtime"), Some("type-mismatch")),
            "{j}"
        );
        assert_eq!(
            (e["component"].as_str(), e["path"].as_str()),
            (Some("Slider"), Some("/value"))
        );
        assert_eq!(e["statementId"].as_str(), Some("s"));
    }

    #[test]
    fn an_optional_prop_that_falls_back_is_reported_too() {
        let r = render(
            "root = Card(\"T\", [s])\n$v = 2\ns = Slider(\"V\", $v, $v + 1)",
            true,
        );
        let j = json(&r);
        assert_eq!(j["root"]["props"]["children"][0]["props"]["hint"], "none");
        assert_eq!(j["errors"][0]["path"].as_str(), Some("/hint"), "{j}");
    }

    #[test]
    fn a_literal_of_the_wrong_type_is_reported_once_by_the_analyzer() {
        let j = json(&render(
            "root = Card(\"T\", [Slider(\"V\", \"three\"), Text(\"k\")])",
            true,
        ));
        let errors = j["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{j}");
        assert_eq!(errors[0]["source"].as_str(), Some("parser"));
    }

    #[test]
    fn a_stream_in_progress_reports_no_runtime_mismatch() {
        let src = "root = Card(\"T\", [s, t])\n$n = \"x\"\ns = Slider(\"V\", \"a\" + $n)\nt = Text(\"kept\")";
        assert_eq!(json(&render(src, false))["errors"], serde_json::json!([]));
    }
}
