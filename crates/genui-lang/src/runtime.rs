//! The action and data runtime (spec sections 5.3, 6.1 to 6.4), with no I/O.
//!
//! The core still never fetches and never runs a host effect. It says which tool calls are
//! due ([`ToolCall`]), the host makes them and answers with [`Stream::tool_result`], and the
//! results are read by later renders. A click runs the action's steps here, in order, against
//! the live state ([`Stream::dispatch`]); host effects come back as events. A `@Run` of a
//! mutation suspends the plan until the host answers that call.
//!
//! Tool results and mutation status are host-supplied state, like `set_state`: they survive
//! re-parses, so a stream still equals a batch render with the same inputs.

use std::collections::VecDeque;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value as Json};

use crate::document::{Document, Kind};
use crate::error::OpenUIError;
use crate::eval::{Evaluator, Host, Mode, ToolResults};
use crate::library::Library;
use crate::parser::Expr;
use crate::value::{Step, Value};
use crate::Stream;

/// A tool call the host should make, then answer with [`Stream::tool_result`] and the same `id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolCall {
    pub id: u64,
    /// `query` or `mutation`.
    pub kind: &'static str,
    /// The `Query` or `Mutation` statement.
    pub statement: String,
    pub tool: String,
    pub args: Json,
    /// A query's refresh interval in seconds: the host calls [`Stream::invalidate`] on that
    /// timer. Absent for mutations and queries without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<f64>,
}

/// What one click or one tool answer produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Dispatch {
    /// Host events in order, in the shape of section 6.3.
    pub events: Vec<Json>,
    /// Tool calls now due: a mutation the plan waits on, and queries whose arguments changed.
    pub calls: Vec<ToolCall>,
    /// Why a step did not run (a mutation already loading, a failed mutation).
    pub errors: Vec<OpenUIError>,
}

/// One query's fetch state (section 6.1).
#[derive(Debug, Clone, Default)]
pub(crate) struct QueryState {
    /// The tool and arguments last requested, as JSON. `None` until the first call, and after
    /// `invalidate`, which makes the next `tool_calls` request it again.
    requested: Option<(String, Json)>,
    /// The id of the call in flight. A result for any other id is stale and dropped.
    in_flight: Option<u64>,
    error: Option<String>,
}

/// A plan waiting for a mutation: the steps after its `@Run`.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    id: u64,
    mutation: String,
    rest: VecDeque<Step>,
    form: Option<String>,
}

/// Runtime state held by a [`Stream`]. Cleared with the rest of the state when a new reply
/// starts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Runtime {
    pub(crate) results: ToolResults,
    queries: IndexMap<String, QueryState>,
    plans: Vec<Plan>,
    next_id: u64,
    /// Form fields (section 5.3): a page-level field by its name, a form by its name holding
    /// its fields. Each field is `{value, componentType}`.
    fields: IndexMap<String, Value>,
}

impl Runtime {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

fn str_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        v if v.is_nullish() => String::new(),
        v => v.to_js_string(),
    }
}

fn tool_error(kind: &'static str, code: &str, id: &str, message: String) -> OpenUIError {
    OpenUIError {
        source: kind,
        ..OpenUIError::runtime(code, Some(id.to_string()), message)
    }
}

/// Follow a JSON pointer (RFC 6901) through an evaluated tree, the way the summary is laid out:
/// a component is `{"type", "props": {...}}`, arrays and objects as they are.
fn at_pointer<'v>(mut v: &'v Value, pointer: &str) -> Option<&'v Value> {
    if pointer.is_empty() {
        return Some(v);
    }
    let rest = pointer.strip_prefix('/')?;
    let segs: Vec<String> = rest
        .split('/')
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect();
    let mut i = 0;
    while i < segs.len() {
        let seg = &segs[i];
        v = match v {
            Value::Element(e) => {
                if seg != "props" {
                    return None;
                }
                i += 1;
                e.props.get(segs.get(i)?)?
            }
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            Value::Object(m) => m.get(seg)?,
            _ => return None,
        };
        i += 1;
    }
    Some(v)
}

impl Stream {
    fn live_doc(&self, lib: &Library) -> Document {
        Document::parse(&self.buf, lib, self.ended)
    }

    /// The state the host sees for this render: `$` variables, plain.
    fn form_state(&self, form: Option<&str>) -> Json {
        if let Some(f) = form {
            if let Some(v @ Value::Object(_)) = self.rt.fields.get(f) {
                let mut m = Map::new();
                m.insert(f.to_string(), v.to_plain_json());
                return Json::Object(m);
            }
        }
        let mut m: Map<String, Json> = self
            .state
            .iter()
            .map(|(k, v)| (k.clone(), v.to_plain_json()))
            .collect();
        for (k, v) in &self.rt.fields {
            m.insert(k.clone(), v.to_plain_json());
        }
        Json::Object(m)
    }

    fn event(
        &self,
        kind: &str,
        message: String,
        params: Map<String, Json>,
        form: Option<&str>,
    ) -> Json {
        let mut e = Map::new();
        e.insert("type".into(), Json::String(kind.to_string()));
        e.insert("humanFriendlyMessage".into(), Json::String(message));
        e.insert("params".into(), Json::Object(params));
        if let Some(f) = form {
            e.insert("formName".into(), Json::String(f.to_string()));
        }
        e.insert("formState".into(), self.form_state(form));
        Json::Object(e)
    }

    /// A form field the user changed (section 5.3). `form` is the name of the nearest form
    /// around the field, which only the host's components know; `None` for a page-level field.
    /// Fields are kept across re-parses and reach the host in each event's `formState`.
    pub fn set_field(
        &mut self,
        form: Option<&str>,
        name: &str,
        value: Value,
        component_type: Option<&str>,
    ) {
        let mut field = IndexMap::new();
        field.insert("value".to_string(), value);
        field.insert(
            "componentType".to_string(),
            component_type.map_or(Value::Null, |c| Value::Str(c.to_string())),
        );
        let field = Value::Object(field);
        match form {
            None => {
                self.rt.fields.insert(name.to_string(), field);
            }
            Some(f) => {
                let entry = self
                    .rt
                    .fields
                    .entry(f.to_string())
                    .or_insert_with(|| Value::Object(IndexMap::new()));
                if !matches!(entry, Value::Object(_)) {
                    *entry = Value::Object(IndexMap::new());
                }
                if let Value::Object(m) = entry {
                    m.insert(name.to_string(), field);
                }
            }
        }
    }

    /// The form fields set so far: page-level fields and forms, as in an event's `formState`.
    pub fn fields(&self) -> Json {
        Json::Object(
            self.rt
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), v.to_plain_json()))
                .collect(),
        )
    }

    /// The queries due now (section 6.1). Nothing runs while the reply streams. A query is due
    /// when its tool and arguments differ from its last request (or after `invalidate`), every
    /// query it reads has a result and no error, and it is not in a `query-cycle`. Calling this
    /// marks the returned calls as in flight, so the same call is not returned twice.
    pub fn tool_calls(&mut self, lib: &Library, host: &dyn Host) -> Vec<ToolCall> {
        if !self.ended {
            return Vec::new();
        }
        host.begin_render();
        let doc = self.live_doc(lib);
        let deps = doc.query_deps();
        let cycles = doc.query_cycles();
        let mut calls = Vec::new();
        let mut spent = 0;
        for (name, reads) in &deps {
            if cycles.contains(name) {
                continue;
            }
            let ready = reads.iter().all(|d| {
                !cycles.contains(d)
                    && self.rt.results.queries.contains_key(d)
                    && self.rt.queries.get(d).is_none_or(|q| q.error.is_none())
            });
            if !ready {
                continue;
            }
            let Some(Expr::Query(args)) = doc.get(name).map(|s| &s.expr) else {
                continue;
            };
            let (tool, call_args, refresh) = {
                let mut ev = Evaluator::new(&doc, lib, &self.state, host, Mode::Render)
                    .with_tools(&self.rt.results)
                    .with_steps_spent(spent);
                let tool = args.first().map(|a| str_of(&ev.val(a))).unwrap_or_default();
                let a = args
                    .get(1)
                    .map_or(Value::Object(IndexMap::new()), |a| ev.val(a));
                let call_args = ev.summarize(&a);
                let refresh = args
                    .get(3)
                    .map(|r| ev.val(r).to_number())
                    .filter(|r| *r > 0.0);
                spent = ev.steps_spent();
                if ev.limit_hit() {
                    break;
                }
                (tool, call_args, refresh)
            };
            let key = (tool.clone(), call_args.clone());
            let q = self.rt.queries.entry(name.clone()).or_default();
            if q.requested.as_ref() == Some(&key) {
                continue;
            }
            q.requested = Some(key);
            let id = {
                self.rt.next_id += 1;
                self.rt.next_id
            };
            let q = self.rt.queries.get_mut(name).expect("inserted above");
            q.in_flight = Some(id);
            calls.push(ToolCall {
                id,
                kind: "query",
                statement: name.clone(),
                tool,
                args: call_args,
                refresh,
            });
        }
        calls
    }

    /// Fetch state of every query the host was asked to run, for loading indicators (the
    /// `__openui_loading`, `__openui_refetching` and `__openui_errors` of section 6.1).
    pub fn query_status(&self) -> Json {
        Json::Object(
            self.rt
                .queries
                .iter()
                .map(|(k, q)| {
                    let has = self.rt.results.queries.contains_key(k);
                    let mut m = Map::new();
                    m.insert("loading".into(), Json::Bool(q.in_flight.is_some() && !has));
                    m.insert(
                        "refetching".into(),
                        Json::Bool(q.in_flight.is_some() && has),
                    );
                    m.insert(
                        "error".into(),
                        q.error.clone().map_or(Json::Null, Json::String),
                    );
                    (k.clone(), Json::Object(m))
                })
                .collect(),
        )
    }

    /// Fetch a query again on the next `tool_calls`: a refresh timer, or a retry after an error.
    pub fn invalidate(&mut self, statement: &str) {
        if let Some(q) = self.rt.queries.get_mut(statement) {
            q.requested = None;
        }
    }

    /// The host's answer to a [`ToolCall`]: `Ok(result)` or `Err(message)`. A message that
    /// starts with `tool-not-found:` or `mcp-error:` reports that code (section 6.4: a missing
    /// tool); any other is `tool-error`.
    ///
    /// A query result replaces its defaults in later renders; an error keeps the last good
    /// data. A result for a call that was superseded is dropped. A mutation's answer sets its
    /// status and resumes or stops the plan that ran it. The returned dispatch holds that
    /// plan's events and every call now due. An unknown `id` is ignored.
    pub fn tool_result(
        &mut self,
        lib: &Library,
        host: &dyn Host,
        id: u64,
        result: Result<Value, String>,
    ) -> Dispatch {
        let mut out = Dispatch::default();
        if let Some(name) = self
            .rt
            .queries
            .iter()
            .find(|(_, q)| q.in_flight == Some(id))
            .map(|(k, _)| k.clone())
        {
            let q = self.rt.queries.get_mut(&name).expect("found above");
            q.in_flight = None;
            match result {
                Ok(v) => {
                    q.error = None;
                    self.rt.results.queries.insert(name, v);
                }
                Err(e) => {
                    let (code, msg) = split_code(&e);
                    out.errors.push(tool_error("query", code, &name, msg));
                    q.error = Some(e);
                }
            }
        } else if let Some(i) = self.rt.plans.iter().position(|p| p.id == id) {
            let plan = self.rt.plans.remove(i);
            let mut status = IndexMap::new();
            match result {
                Ok(v) => {
                    status.insert("status".into(), Value::Str("success".into()));
                    status.insert("data".into(), v);
                    status.insert("error".into(), Value::Null);
                    self.rt
                        .results
                        .mutations
                        .insert(plan.mutation, Value::Object(status));
                    self.run_steps(lib, host, plan.rest, plan.form, &mut out);
                }
                Err(e) => {
                    let (code, msg) = split_code(&e);
                    out.errors
                        .push(tool_error("mutation", code, &plan.mutation, msg.clone()));
                    status.insert("status".into(), Value::Str("error".into()));
                    status.insert("data".into(), Value::Null);
                    status.insert("error".into(), Value::Str(msg));
                    self.rt
                        .results
                        .mutations
                        .insert(plan.mutation, Value::Object(status));
                }
            }
        }
        out.calls.extend(self.tool_calls(lib, host));
        out
    }

    /// The user triggered an action. `pointer` is the JSON pointer of an action value in the
    /// last render's `root` (`/props/children/0/props/action`), or `None` for a component with
    /// no action, which sends `continue_conversation` with `label` (section 6.3). `form` is the
    /// nearest form around the component, which only the host's components know.
    ///
    /// The tree is evaluated again with the current state, so the pointer must come from a
    /// render made after the last state change. Steps run in order: `@Set` evaluates its value
    /// now, `@Reset` restores defaults, `@Run` refetches a query or starts a mutation and
    /// suspends the rest until [`Stream::tool_result`]. Errors when the pointer names no action.
    pub fn dispatch(
        &mut self,
        lib: &Library,
        host: &dyn Host,
        pointer: Option<&str>,
        form: Option<&str>,
        label: &str,
    ) -> Result<Dispatch, String> {
        let mut out = Dispatch::default();
        let Some(pointer) = pointer else {
            let e = self.event("continue_conversation", label.to_string(), Map::new(), form);
            out.events.push(e);
            return Ok(out);
        };
        let steps = {
            let doc = self.live_doc(lib);
            let root = doc
                .root_value_live(lib, &self.state, &self.rt.results, host)
                .ok_or_else(|| "nothing is rendered".to_string())?;
            match at_pointer(&root, pointer) {
                Some(Value::Action(steps)) => steps.clone(),
                _ => return Err(format!("no action at {pointer:?}")),
            }
        };
        self.run_steps(lib, host, steps.into(), form.map(str::to_string), &mut out);
        out.calls.extend(self.tool_calls(lib, host));
        Ok(out)
    }

    /// Run steps until the end, a failed step, or a mutation to wait for.
    fn run_steps(
        &mut self,
        lib: &Library,
        host: &dyn Host,
        mut steps: VecDeque<Step>,
        form: Option<String>,
        out: &mut Dispatch,
    ) {
        host.begin_steps();
        let doc = self.live_doc(lib);
        let f = form.as_deref();
        let mut spent = 0;
        let mut defaults = None;
        while let Some(step) = steps.pop_front() {
            match step {
                Step::Set {
                    target,
                    value,
                    locals,
                } => {
                    let v = {
                        let mut ev = Evaluator::new(&doc, lib, &self.state, host, Mode::Render)
                            .with_tools(&self.rt.results)
                            .with_steps_spent(spent);
                        let v = ev.set_value(&value, &locals);
                        spent = ev.steps_spent();
                        out.errors.extend(ev.limit_errors().iter().cloned());
                        v
                    };
                    self.set_state(&target, v);
                }
                Step::Reset { targets } => {
                    let d = defaults.get_or_insert_with(|| doc.initial_state(lib, host));
                    for t in targets {
                        let v = d.get(&t).cloned().unwrap_or(Value::Null);
                        self.user.remove(&t);
                        self.state.insert(t, v);
                    }
                }
                Step::Run { target } => match doc.get(&target).map(|s| (s.kind, &s.expr)) {
                    Some((Kind::Query, _)) => self.invalidate(&target),
                    Some((Kind::Mutation, Expr::Mutation(args))) => {
                        if self.rt.plans.iter().any(|p| p.mutation == target) {
                            out.errors.push(tool_error(
                                "mutation",
                                "runtime-error",
                                &target,
                                format!("`{target}` is already running"),
                            ));
                            return;
                        }
                        let (tool, call_args) = {
                            let mut ev = Evaluator::new(&doc, lib, &self.state, host, Mode::Render)
                                .with_tools(&self.rt.results)
                                .with_steps_spent(spent);
                            let tool = args.first().map(|a| str_of(&ev.val(a))).unwrap_or_default();
                            let a = args
                                .get(1)
                                .map_or(Value::Object(IndexMap::new()), |a| ev.val(a));
                            let call_args = ev.summarize(&a);
                            out.errors.extend(ev.limit_errors().iter().cloned());
                            (tool, call_args)
                        };
                        let mut status = IndexMap::new();
                        status.insert("status".into(), Value::Str("loading".into()));
                        status.insert("data".into(), Value::Null);
                        status.insert("error".into(), Value::Null);
                        self.rt
                            .results
                            .mutations
                            .insert(target.clone(), Value::Object(status));
                        let id = self.rt.id();
                        out.calls.push(ToolCall {
                            id,
                            kind: "mutation",
                            statement: target.clone(),
                            tool,
                            args: call_args,
                            refresh: None,
                        });
                        self.rt.plans.push(Plan {
                            id,
                            mutation: target,
                            rest: steps,
                            form,
                        });
                        return;
                    }
                    _ => {}
                },
                Step::ToAssistant { message, context } => {
                    let mut params = Map::new();
                    if let Some(c) = context {
                        params.insert("context".into(), summarize(&doc, lib, host, &c));
                    }
                    let e = self.event("continue_conversation", str_of(&message), params, f);
                    out.events.push(e);
                }
                Step::OpenUrl { url } => {
                    let mut params = Map::new();
                    params.insert("url".into(), Json::String(str_of(&url)));
                    out.events
                        .push(self.event("open_url", String::new(), params, f));
                }
                Step::Custom { name, params } => {
                    let p: Map<String, Json> = params
                        .iter()
                        .map(|(k, v)| (k.clone(), summarize(&doc, lib, host, v)))
                        .collect();
                    out.events.push(self.event(&name, String::new(), p, f));
                }
            }
        }
    }
}

/// A value as the summary writes it (components and actions keep their shape).
fn summarize(doc: &Document, lib: &Library, host: &dyn Host, v: &Value) -> Json {
    let state = crate::StateStore::new();
    Evaluator::new(doc, lib, &state, host, Mode::Render).summarize(v)
}

/// `"tool-not-found: no tool x"` gives the code `tool-not-found`; anything else is `tool-error`.
fn split_code(e: &str) -> (&'static str, String) {
    for code in ["tool-not-found", "mcp-error", "tool-error"] {
        if let Some(rest) = e.strip_prefix(code).and_then(|r| r.strip_prefix(':')) {
            return (code, rest.trim().to_string());
        }
    }
    ("tool-error", e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoHost;

    fn lib() -> Library {
        Library::from_json(include_str!("../tests/fixtures/1.0/library.json")).unwrap()
    }

    fn finished(src: &str, lib: &Library) -> Stream {
        let mut s = Stream::new();
        s.push(src);
        s.finish(lib, &NoHost);
        s
    }

    #[test]
    fn a_set_sees_an_earlier_set_in_the_same_plan() {
        let lib = lib();
        let mut s = finished(
            "$a = 0\n$b = 0\nroot = Stack([Button(\"Go\", Action([@Set($a, 1), @Set($b, $a + 1)]))])",
            &lib,
        );
        s.dispatch(
            &lib,
            &NoHost,
            Some("/props/children/0/props/action"),
            None,
            "",
        )
        .unwrap();
        assert_eq!(s.state()["$b"].to_number(), 2.0);
    }

    #[test]
    fn a_set_after_a_mutation_reads_its_data() {
        let lib = lib();
        let mut s = finished(
            "$id = null\nm = Mutation(\"create\", {})\nroot = Stack([Button(\"Go\", Action([@Run(m), @Set($id, m.data.id)]))])",
            &lib,
        );
        let d = s
            .dispatch(
                &lib,
                &NoHost,
                Some("/props/children/0/props/action"),
                None,
                "",
            )
            .unwrap();
        assert_eq!(d.calls.len(), 1);
        assert_eq!(d.calls[0].kind, "mutation");
        let json: Json = serde_json::json!({"id": 9});
        s.tool_result(&lib, &NoHost, d.calls[0].id, Ok(Value::from_json(&json)));
        assert_eq!(s.state()["$id"].to_number(), 9.0);
    }

    #[test]
    fn a_failed_mutation_stops_the_plan() {
        let lib = lib();
        let mut s = finished(
            "m = Mutation(\"create\", {})\nroot = Stack([Button(\"Go\", Action([@Run(m), @ToAssistant(\"x\")]))])",
            &lib,
        );
        let d = s
            .dispatch(
                &lib,
                &NoHost,
                Some("/props/children/0/props/action"),
                None,
                "",
            )
            .unwrap();
        let r = s.tool_result(&lib, &NoHost, d.calls[0].id, Err("boom".into()));
        assert!(r.events.is_empty());
        assert_eq!(r.errors[0].code, "tool-error");
        assert_eq!(r.errors[0].source, "mutation");
        let st = s.rt.results.mutations["m"].to_plain_json();
        assert_eq!(st["status"], "error");
    }

    #[test]
    fn a_second_run_while_loading_is_rejected() {
        let lib = lib();
        let mut s = finished(
            "m = Mutation(\"create\", {})\nroot = Stack([Button(\"Go\", Action([@Run(m), @ToAssistant(\"x\")]))])",
            &lib,
        );
        let p = Some("/props/children/0/props/action");
        let first = s.dispatch(&lib, &NoHost, p, None, "").unwrap();
        assert_eq!(first.calls.len(), 1);
        let second = s.dispatch(&lib, &NoHost, p, None, "").unwrap();
        assert!(second.calls.is_empty());
        assert_eq!(second.errors.len(), 1);
    }

    #[test]
    fn a_stale_query_result_is_dropped() {
        let lib = lib();
        let mut s = finished(
            "$q = \"a\"\nt = Query(\"search\", {q: $q}, {n: 0})\nroot = Stack([Metric(\"N\", t.n)])",
            &lib,
        );
        let first = s.tool_calls(&lib, &NoHost);
        assert_eq!(first.len(), 1);
        s.set_state("$q", Value::Str("b".into()));
        let second = s.tool_calls(&lib, &NoHost);
        assert_eq!(second[0].args["q"], "b");
        let n = |v: f64| {
            let mut m = IndexMap::new();
            m.insert("n".to_string(), Value::Num(v));
            Value::Object(m)
        };
        s.tool_result(&lib, &NoHost, first[0].id, Ok(n(1.0)));
        assert!(!s.rt.results.queries.contains_key("t"));
        s.tool_result(&lib, &NoHost, second[0].id, Ok(n(2.0)));
        let r = s.finish(&lib, &NoHost);
        assert_eq!(r.root["props"]["children"][0]["props"]["value"], 2);
        // Nothing changed: no new call.
        assert!(s.tool_calls(&lib, &NoHost).is_empty());
    }

    #[test]
    fn a_query_waits_for_the_query_it_reads() {
        let lib = lib();
        let mut s = finished(
            "a = Query(\"one\", {}, {id: 0})\nb = Query(\"two\", {id: a.id}, {})\nroot = Stack([])",
            &lib,
        );
        let calls = s.tool_calls(&lib, &NoHost);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].statement, "a");
        let json: Json = serde_json::json!({"id": 5});
        let d = s.tool_result(&lib, &NoHost, calls[0].id, Ok(Value::from_json(&json)));
        assert_eq!(d.calls.len(), 1);
        assert_eq!(d.calls[0].args["id"], 5);
    }

    #[test]
    fn queries_that_read_each_other_report_query_cycle_and_never_run() {
        let lib = lib();
        let mut s = Stream::new();
        s.push("a = Query(\"one\", {x: b.x}, {})\nb = Query(\"two\", {x: a.x}, {})\nc = Query(\"three\", {x: a.x}, {})\nroot = Stack([])");
        let r = s.finish(&lib, &NoHost);
        let codes: Vec<_> = r
            .errors
            .iter()
            .filter(|e| e.code == "query-cycle")
            .map(|e| e.statement_id.clone().unwrap())
            .collect();
        assert_eq!(codes, ["a", "b"]);
        assert!(s.tool_calls(&lib, &NoHost).is_empty());
    }

    #[test]
    fn a_huge_tool_result_is_charged_not_copied_for_free() {
        let lib = lib();
        let mut s = finished(
            "t = Query(\"x\", {}, {rows: []})\nroot = Stack([Metric(\"A\", @Count(t.rows)), Metric(\"B\", @Count(t.rows))])",
            &lib,
        );
        let calls = s.tool_calls(&lib, &NoHost);
        let rows = Value::Array(vec![Value::Num(1.0); 300_000]);
        let mut m = IndexMap::new();
        m.insert("rows".to_string(), rows);
        s.tool_result(&lib, &NoHost, calls[0].id, Ok(Value::Object(m)));
        let r = s.finish(&lib, &NoHost);
        assert!(
            r.errors
                .iter()
                .any(|e| e.message.contains("evaluation stopped")),
            "{:?}",
            r.errors
        );
    }

    #[test]
    fn nothing_runs_while_the_reply_streams() {
        let lib = lib();
        let mut s = Stream::new();
        s.push("t = Query(\"x\", {}, {})\nroot = Stack([])\n");
        s.render(&lib, &NoHost);
        assert!(s.tool_calls(&lib, &NoHost).is_empty());
    }

    #[test]
    fn a_pointer_that_names_no_action_is_an_error() {
        let lib = lib();
        let mut s = finished("root = Stack([Text(\"x\")])", &lib);
        assert!(s
            .dispatch(&lib, &NoHost, Some("/props/children/0"), None, "")
            .is_err());
        assert!(s
            .dispatch(&lib, &NoHost, Some("/props/nope"), None, "")
            .is_err());
    }
}
