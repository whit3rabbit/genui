//! A parsed program (section 2) and its render (sections 2.2, 2.3, 4).

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value as Json;

use crate::analyze::{reach, refs, Checker, Refs};
use crate::diagnostics::{Collector, Diagnostic};
use crate::error::OpenUIError;
use crate::eval::{Evaluator, Host, Mode, ToolResults};
use crate::jsx::Format;
use crate::lexer::lex;
use crate::library::Library;
use crate::parser::{parse_statement_noted, split, Expr};
use crate::prepare::prepare;
use crate::value::Value;
use crate::StateStore;

/// Largest reply accepted. Larger input is refused whole, never truncated.
pub const MAX_SOURCE_BYTES: usize = 512 * 1024;
/// Most statements in one program.
pub const MAX_STATEMENTS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Value,
    State,
    Query,
    Mutation,
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub name: String,
    pub kind: Kind,
    pub expr: Expr,
    /// Section 4, rule 1. Statements still streaming are not completed.
    pub completed: bool,
    pub needed_closing: bool,
}

#[derive(Debug, Clone)]
pub struct Document {
    stmts: IndexMap<String, Statement>,
    pub final_: bool,
    /// The input ended inside an unclosed string or bracket.
    pub incomplete: bool,
    errors: Vec<OpenUIError>,
    diagnostics: Vec<Diagnostic>,
    fatal: Option<OpenUIError>,
}

/// One render: the summary tree hosts draw from, plus what the parse found.
#[derive(Debug, Clone, Serialize)]
pub struct Rendered {
    /// Appendix B summary of the entry, or null when nothing renders.
    pub root: Json,
    pub errors: Vec<OpenUIError>,
    pub unresolved: Vec<String>,
    pub orphans: Vec<String>,
    pub incomplete: bool,
    /// Text the parser dropped or cut without an OpenUI error (`diagnostics.rs`). Kept out
    /// of `errors`, whose content the OpenUI fixtures fix.
    pub diagnostics: Vec<Diagnostic>,
}

impl Document {
    /// Parse reply text. `final_` is the host's end-of-stream signal (section 4, rule 7).
    pub fn parse(text: &str, lib: &Library, final_: bool) -> Document {
        let mut doc = Document {
            stmts: IndexMap::new(),
            final_,
            incomplete: false,
            errors: Vec::new(),
            diagnostics: Vec::new(),
            fatal: None,
        };
        if text.len() > MAX_SOURCE_BYTES {
            doc.fatal = Some(OpenUIError::parser(
                "limit-exceeded",
                None,
                format!("the reply is larger than {MAX_SOURCE_BYTES} bytes"),
            ));
            return doc;
        }
        if lib.format == Format::Jsx {
            doc.read_jsx(text, lib);
            return doc;
        }
        let prepared = prepare(text);
        let lexed = lex(&prepared);
        let raws = split(&lexed.tokens, lexed.unterminated_string, final_);
        doc.incomplete = raws.last().is_some_and(|r| r.needed_closing);

        let mut found = Collector::new(lib, &prepared, &lexed.skipped);
        for raw in &raws {
            let noted = parse_statement_noted(raw);
            if raw.completed || final_ {
                found.statement(raw, &noted);
            }
            let (name, expr) = match noted.result {
                Ok(parsed) => parsed,
                // Nested past parser::MAX_DEPTH: dropped, and said so (a syntax error is
                // only a diagnostic, since the fixtures expect no error for it).
                Err(Some(name)) => {
                    // Like other parser errors, held back while the statement still streams,
                    // and not reported when a completed statement of that name stays.
                    let kept_instead = !raw.completed
                        && raw.needed_closing
                        && doc.stmts.get(&name).is_some_and(|s| s.completed);
                    if (!raw.completed && !final_) || kept_instead {
                        continue;
                    }
                    doc.errors.push(OpenUIError::parser(
                        "limit-exceeded",
                        Some(name),
                        format!(
                            "the statement nests deeper than {} levels, or chains more than {} \
                             operators, and was left out",
                            crate::parser::MAX_DEPTH,
                            crate::parser::MAX_HEIGHT
                        ),
                    ));
                    continue;
                }
                Err(None) => continue,
            };
            // A pending statement that needed implicit closing never replaces a completed one.
            if !raw.completed
                && raw.needed_closing
                && doc.stmts.get(&name).is_some_and(|s| s.completed)
            {
                continue;
            }
            let kind = match &expr {
                Expr::Query(_) => Kind::Query,
                Expr::Mutation(_) => Kind::Mutation,
                _ if name.starts_with('$') => Kind::State,
                _ => Kind::Value,
            };
            doc.stmts.insert(
                name.clone(),
                Statement {
                    name,
                    kind,
                    expr,
                    completed: raw.completed,
                    needed_closing: raw.needed_closing,
                },
            );
            if doc.stmts.len() > MAX_STATEMENTS {
                doc.fatal = Some(OpenUIError::parser(
                    "limit-exceeded",
                    None,
                    format!("more than {MAX_STATEMENTS} statements"),
                ));
                doc.diagnostics = found.finish();
                return doc;
            }
        }
        doc.diagnostics = found.finish();

        if final_ && doc.stmts.is_empty() && !prepared.is_empty() {
            doc.fatal = Some(OpenUIError::parser(
                "parse-failed",
                None,
                "the response has no statements",
            ));
            return doc;
        }

        doc.check(lib);
        doc
    }

    fn check(&mut self, lib: &Library) {
        // Errors of a statement still streaming are not reported (Appendix A).
        for s in self.stmts.values().filter(|s| s.completed || self.final_) {
            let mut c = Checker::new(lib, self.final_, &s.name);
            c.walk(&s.expr);
            self.errors.extend(c.errors);
        }
    }

    /// The same statements from a JSX page (`jsx.rs`). The page itself is `root`, which
    /// streams to the end.
    fn read_jsx(&mut self, text: &str, lib: &Library) {
        let page = crate::jsx::parse(text, lib, self.final_);
        self.incomplete = page.incomplete;
        self.diagnostics = page.diagnostics;
        let limit = |m: String| OpenUIError::parser("limit-exceeded", None, m);
        if page.stmts.len() > MAX_STATEMENTS {
            self.fatal = Some(limit(format!("more than {MAX_STATEMENTS} statements")));
            return;
        }
        self.errors.extend(page.limit.map(|m| limit(m.to_string())));
        if self.final_ && page.stmts.is_empty() && !page.blank {
            self.fatal = Some(OpenUIError::parser(
                "parse-failed",
                None,
                "nothing in the response can be shown",
            ));
            return;
        }
        for (name, expr) in page.stmts {
            let statement = Statement {
                kind: if name.starts_with('$') {
                    Kind::State
                } else {
                    Kind::Value
                },
                completed: self.final_ || name != "root",
                needed_closing: false,
                name: name.clone(),
                expr,
            };
            self.stmts.insert(name, statement);
        }
        self.check(lib);
    }

    pub fn get(&self, name: &str) -> Option<&Statement> {
        self.stmts.get(name)
    }

    pub fn statements(&self) -> impl Iterator<Item = &Statement> {
        self.stmts.values()
    }

    /// State defaults (section 5.1), evaluated once in program order, plus every undeclared
    /// `$name` as null. See [`Document::initial_state_report`] for the error a limit gives.
    pub fn initial_state(&self, lib: &Library, host: &dyn Host) -> StateStore {
        self.initial_state_report(lib, host).0
    }

    /// As [`Document::initial_state`], plus the limit errors met while evaluating defaults.
    /// All defaults share one `eval::MAX_STEPS` budget (separate from the render's), so a
    /// program cannot multiply its work by declaring many expensive defaults; defaults past
    /// it are null. A default cut by a size or depth limit is stored as cut, and the render
    /// only reads the stored value, so those errors are reported here, naming the default.
    /// Other errors in defaults are not reported.
    pub fn initial_state_report(
        &self,
        lib: &Library,
        host: &dyn Host,
    ) -> (StateStore, Vec<OpenUIError>) {
        let mut store = StateStore::new();
        let mut spent = 0;
        let mut errors: Vec<OpenUIError> = Vec::new();
        for s in self.stmts.values().filter(|s| s.kind == Kind::State) {
            let v = {
                let mut ev =
                    Evaluator::new(self, lib, &store, host, Mode::Default).with_steps_spent(spent);
                let v = ev.val(&s.expr);
                spent = ev.steps_spent();
                for e in ev.limit_errors() {
                    let mut e = e.clone();
                    if e.message.starts_with("evaluation stopped after") {
                        e.message = format!(
                            "state defaults stopped after {} steps; later defaults are null",
                            crate::eval::MAX_STEPS
                        );
                    }
                    e.statement_id = Some(s.name.clone());
                    // Once the budget is gone every later default stops too: report once.
                    if !errors.iter().any(|x| x.message == e.message) {
                        errors.push(e);
                    }
                }
                v
            };
            store.insert(s.name.clone(), v);
        }
        let mut r = Refs::default();
        self.stmts.values().for_each(|s| refs(&s.expr, &mut r));
        for n in r.states {
            store.entry(n).or_insert(Value::Null);
        }
        (store, errors)
    }

    /// Like `initial_state`, keeping every value of `previous` (section 5.1: parsing again
    /// never overwrites a value the user produced and never deletes a key). Drops the limit
    /// errors of defaults; use [`Document::initial_state_report`] to show them.
    pub fn state_over(&self, lib: &Library, host: &dyn Host, previous: &StateStore) -> StateStore {
        let mut store = self.initial_state(lib, host);
        for (k, v) in previous {
            store.insert(k.clone(), v.clone());
        }
        store
    }

    /// The first value statement that calls the library's root component (section 2.2).
    fn fallback_entry(&self, lib: &Library) -> Option<&str> {
        let root = lib.root.as_deref()?;
        self.stmts
            .values()
            .find(|s| s.kind == Kind::Value && matches!(&s.expr, Expr::Comp(n, _) if n == root))
            .map(|s| s.name.as_str())
    }

    pub fn render(&self, lib: &Library, state: &StateStore, host: &dyn Host) -> Rendered {
        self.render_live(lib, state, &ToolResults::default(), host)
    }

    /// As [`Document::render`], with query references reading the host's results and
    /// mutation references their status (`runtime.rs`).
    pub fn render_live(
        &self,
        lib: &Library,
        state: &StateStore,
        tools: &ToolResults,
        host: &dyn Host,
    ) -> Rendered {
        host.begin_render();
        let mut errors = self.errors.clone();
        if let Some(f) = &self.fatal {
            errors.push(f.clone());
            return Rendered {
                root: Json::Null,
                errors,
                unresolved: Vec::new(),
                orphans: Vec::new(),
                incomplete: self.incomplete,
                diagnostics: self.diagnostics.clone(),
            };
        }
        let (entry, fallback) = if self.stmts.contains_key("root") {
            (Some("root"), false)
        } else {
            (self.fallback_entry(lib), true)
        };

        let mut ev = Evaluator::new(self, lib, state, host, Mode::Render).with_tools(tools);
        let root = entry.and_then(|n| match ev.eval_ref(n).0 {
            v @ Value::Element(_) => Some(v),
            _ => None,
        });
        if self.final_ {
            let no_root = |src: fn(&str, Option<String>, String) -> OpenUIError, msg: &str| {
                src("no-root", None, msg.to_string())
            };
            match (entry, fallback, root.is_some()) {
                (None, _, _) => errors.push(no_root(
                    OpenUIError::parser_s,
                    "no `root` statement and no statement calls the root component",
                )),
                (Some(_), false, false) => errors.push(no_root(
                    OpenUIError::runtime_s,
                    "`root` does not evaluate to a component",
                )),
                (Some(_), true, true) => errors.push(
                    no_root(
                        OpenUIError::parser_s,
                        "no `root` statement; rendering the first call to the root component",
                    )
                    .warning(),
                ),
                (Some(_), true, false) => errors.push(no_root(
                    OpenUIError::parser_s,
                    "the fallback entry renders nothing",
                )),
                (Some(_), false, true) => {}
            }
            for name in self.query_cycles() {
                errors.push(OpenUIError::parser(
                    "query-cycle",
                    Some(name),
                    "queries read each other's results; they do not run and keep their defaults",
                ));
            }
        }

        // Reachability: the entry, plus queries, mutations and state declarations, whose
        // references are never orphans.
        let mut roots: Vec<String> = entry.map(str::to_string).into_iter().collect();
        roots.extend(
            self.stmts
                .values()
                .filter(|s| s.kind != Kind::Value)
                .map(|s| s.name.clone()),
        );
        let (reached, missing) = reach(roots, |n| self.stmts.get(n).map(|s| &s.expr));
        let orphans = match entry {
            Some(_) => self
                .stmts
                .values()
                .filter(|s| s.kind == Kind::Value && !reached.contains(&s.name))
                .map(|s| s.name.clone())
                .collect(),
            None => Vec::new(),
        };

        let root_json = match &root {
            Some(v) => ev.summarize(v),
            None => Json::Null,
        };
        let mut unresolved = ev.unresolved.clone();
        unresolved.extend(missing);
        errors.extend(ev.errors);
        Rendered {
            root: root_json,
            errors,
            unresolved: unresolved.into_iter().collect(),
            orphans,
            incomplete: self.incomplete,
            diagnostics: self.diagnostics.clone(),
        }
    }

    /// For each `Query`, the queries whose results its tool name or arguments read, directly
    /// or through value statements (section 6.1). Program order.
    pub fn query_deps(&self) -> IndexMap<String, BTreeSet<String>> {
        let mut out = IndexMap::new();
        for s in self.stmts.values().filter(|s| s.kind == Kind::Query) {
            let Expr::Query(args) = &s.expr else {
                continue;
            };
            let mut r = Refs::default();
            args.iter().take(2).for_each(|a| refs(a, &mut r));
            // Walk value statements; stop at queries, whose own reads are their own edges.
            let mut deps = BTreeSet::new();
            let mut seen = BTreeSet::new();
            let mut queue: Vec<String> = r.names.into_iter().collect();
            while let Some(n) = queue.pop() {
                if !seen.insert(n.clone()) {
                    continue;
                }
                match self.stmts.get(&n) {
                    Some(t) if t.kind == Kind::Query => {
                        deps.insert(n);
                    }
                    Some(t) if t.kind == Kind::Value => {
                        let mut r = Refs::default();
                        refs(&t.expr, &mut r);
                        queue.extend(r.names);
                    }
                    _ => {}
                }
            }
            out.insert(s.name.clone(), deps);
        }
        out
    }

    /// Queries that read their own result through a chain of queries: `query-cycle`.
    pub fn query_cycles(&self) -> Vec<String> {
        let deps = self.query_deps();
        deps.keys()
            .filter(|q| {
                let mut seen = BTreeSet::new();
                let mut stack: Vec<&String> = deps[*q].iter().collect();
                while let Some(n) = stack.pop() {
                    if n == *q {
                        return true;
                    }
                    if seen.insert(n) {
                        stack.extend(deps.get(n).into_iter().flatten());
                    }
                }
                false
            })
            .cloned()
            .collect()
    }

    /// The evaluated entry value, for serialization (section 9.2).
    pub fn root_value(&self, lib: &Library, state: &StateStore, host: &dyn Host) -> Option<Value> {
        self.root_value_live(lib, state, &ToolResults::default(), host)
    }

    /// As [`Document::root_value`], reading the host's tool results.
    pub fn root_value_live(
        &self,
        lib: &Library,
        state: &StateStore,
        tools: &ToolResults,
        host: &dyn Host,
    ) -> Option<Value> {
        host.begin_render();
        let entry = if self.stmts.contains_key("root") {
            Some("root")
        } else {
            self.fallback_entry(lib)
        }?;
        let mut ev = Evaluator::new(self, lib, state, host, Mode::Render).with_tools(tools);
        match ev.eval_ref(entry).0 {
            v @ Value::Element(_) => Some(v),
            _ => None,
        }
    }
}

impl OpenUIError {
    fn parser_s(code: &str, id: Option<String>, msg: String) -> Self {
        OpenUIError::parser(code, id, msg)
    }

    fn runtime_s(code: &str, id: Option<String>, msg: String) -> Self {
        OpenUIError::runtime(code, id, msg)
    }
}
