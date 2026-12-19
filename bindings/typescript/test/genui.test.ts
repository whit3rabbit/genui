// Runs against genui_ffi.wasm built by build-wasm.sh (`npm test` builds it first).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";

import { ErrorCode, Genui, GenuiError, isAction, isComponent, loadGenui, localEnv } from "../src/index.ts";
import type { ComponentNode, Dispatch, ToolCall } from "../src/types.ts";

const here = fileURLToPath(new URL(".", import.meta.url));
const wasmPath = join(here, "../genui_ffi.wasm");
const fixtures = join(here, "../../../crates/genui-lang/tests/fixtures");
const wasm = readFileSync(wasmPath);
const librarySpec = readFileSync(join(fixtures, "1.0/library.json"), "utf8");

const genui = await loadGenui(wasm);

test("ABI version and a module that imports nothing", () => {
  assert.equal(genui.abiVersion(), 2);
  const module = new WebAssembly.Module(wasm);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
});

test("the package exports the complete Intelligent UI spec in schema key order", () => {
  const spec = readFileSync(new URL(import.meta.resolve("genui/intelligent-ui.json")), "utf8");
  assert.equal(spec, readFileSync(join(here, "../../../docs/libraries/intelligent-ui.json"), "utf8"));
  const { components, functions } = JSON.parse(spec);
  assert.equal(Object.keys(components).length, 50);
  assert.equal(Object.keys(functions).length, 59);
  const lib = genui.library(spec);
  try {
    const frame = lib.render('root = Col([Badge(@Upper("ready"), "success")])');
    assert.deepEqual(frame.errors, []);
    assert.deepEqual(frame.root, {
      type: "Col",
      props: { children: [{ type: "Badge", props: { text: "READY", color: "success" } }] },
    });
  } finally {
    lib.free();
  }
});

// Level 1 program cases: input.oui + expected.json. Streaming, editing and validation
// cases need chunks, a patch or rules, and are covered by the Rust suite.
test("conformance program cases render as expected", (t) => {
  const lib = genui.library(librarySpec);
  let ran = 0;
  for (const area of readdirSync(join(fixtures, "1.0"), { withFileTypes: true })) {
    if (!area.isDirectory()) continue;
    for (const name of readdirSync(join(fixtures, "1.0", area.name))) {
      const dir = join(fixtures, "1.0", area.name, name);
      const input = join(dir, "input.oui");
      if (!existsSync(input) || existsSync(join(dir, "patch.oui"))) continue;
      if (existsSync(join(dir, "validation.json"))) continue;
      const text = readFileSync(input, "utf8");
      const expected = JSON.parse(readFileSync(join(dir, "expected.json"), "utf8"));
      const got = lib.render(text, true);
      const where = `${area.name}/${name}`;
      assert.deepEqual(got.root, expected.root, `${where}: root`);
      assert.equal(got.incomplete, expected.incomplete, `${where}: incomplete`);
      assert.deepEqual(new Set(got.unresolved), new Set(expected.unresolved), `${where}: unresolved`);
      assert.deepEqual(new Set(got.orphans), new Set(expected.orphans), `${where}: orphans`);
      assert.deepEqual(
        got.errors.map((e) => e.code).sort(),
        expected.errors.map((e: { code: string }) => e.code).sort(),
        `${where}: error codes`,
      );
      if (expected.state) assert.deepEqual(got.state, expected.state, `${where}: state`);
      ran++;
    }
  }
  lib.free();
  t.diagnostic(`${ran} cases`);
  assert.ok(ran >= 30, `only ${ran} cases ran`);
});

test("a stream split inside a UTF-8 character ends equal to a batch render", () => {
  const lib = genui.library(librarySpec);
  const text = 'root = Stack([t])\nt = Text("café ☕")\n';
  const bytes = new TextEncoder().encode(text);
  const s = lib.stream();
  for (let i = 0; i < bytes.length; i += 3) {
    s.push(bytes.subarray(i, i + 3));
    s.render();
  }
  const streamed = s.finish();
  assert.deepEqual(streamed, lib.render(text, true));
  assert.equal(streamed.errors.length, 0, JSON.stringify(streamed.errors));
  s.free();
  lib.free();
});

test("state set by the user survives later renders", () => {
  const lib = genui.library(librarySpec);
  const s = lib.stream();
  s.push('$n = 1\nroot = Stack([b])\nb = Button("Go", Action([@Set($n, 5)]))\n');
  s.setState("$n", 42);
  assert.equal(s.finish().state.$n, 42);
  assert.throws(() => s.setState("n", 1), { code: ErrorCode.invalidArgument });
  s.free();
  lib.free();
});

test("actions come back as data", () => {
  const lib = genui.library(librarySpec);
  const r = lib.render('root = Stack([b])\nb = Button("Go", Action([@ToAssistant("hi")]))', true);
  assert.ok(isComponent(r.root));
  const button = (r.root.props.children as unknown[])[0];
  assert.ok(isComponent(button as never));
  const action = (button as { props: { action: never } }).props.action;
  assert.ok(isAction(action));
  assert.deepEqual(action, { actions: [{ action: "ToAssistant", args: ["hi"] }] });
  lib.free();
});

test("the prompt is byte-identical to lang-core's", () => {
  const spec = JSON.parse(readFileSync(join(fixtures, "prompt/expected-spec.json"), "utf8"));
  const expected = readFileSync(join(fixtures, "prompt/expected-prompt.txt"), "utf8");
  const lib = genui.library(spec);
  assert.equal(lib.prompt({ tools: spec.tools }), expected);
  lib.free();
});

test("merge and validate", () => {
  assert.equal(
    genui.merge('root = Stack([a])\na = Text("x")', 'a = Text("y")'),
    'root = Stack([a])\na = Text("y")',
  );
  assert.deepEqual(genui.validate("", { required: true }), { result: "invalid", rule: "required" });
  assert.deepEqual(genui.validate("ab", { pattern: "^[a-z]+$" }), { result: "valid" });
  assert.deepEqual(genui.validate("ab", { pattern: "(?=a)" }), {
    result: "unchecked",
    rule: "pattern",
  });
});

test("diagnostics and repair", () => {
  const lib = genui.library({ root: "T", schema: { $defs: { T: { properties: { v: {} } } } } } as never);
  const bad = "root = T(r)\nr = (1 + 2)^3";
  const [d] = lib.render(bad).diagnostics;
  assert.deepEqual([d!.code, d!.severity, d!.statementId, d!.text], ["trailing-tokens", "error", "r", "^3"]);
  assert.match(lib.repairPrompt(bad)!, /`r`/);
  assert.equal(lib.repairPrompt("root = T(1)"), null);
  assert.deepEqual(lib.render("root = T(1)").diagnostics, []);
  lib.free();
});

const clockSpec = {
  root: "T",
  schema: {
    $defs: { T: { properties: { v: {} } } },
    functions: {
      Today: { params: { properties: {} }, returns: { type: "string" } },
      FormatDate: {
        params: { properties: { date: {}, style: { type: "string" } }, required: ["date"] },
        returns: { type: "string" },
      },
    },
  },
} as never;

test("setEnv gives the built-in functions a clock and a zone", () => {
  const lib = genui.library(clockSpec);
  const s = lib.stream();
  s.push("root = T([@Today(), @FormatDate(1791581400000, \"time\")])");
  assert.match(s.finish().errors[0]!.message, /did not set the current time/);
  // 21:30 UTC is 08:30 the next day at +11:00.
  s.setEnv({ nowMs: 1791581400000, offsets: [[0, 660]], seed: 1 });
  const r = s.finish();
  assert.deepEqual(r.errors, []);
  assert.deepEqual((r.root as ComponentNode).props.v, ["2026-10-10", "8:30 AM"]);
  assert.throws(() => s.setEnv({ offsets: [[0, 9999]] }), { code: ErrorCode.invalidArgument });

  // This machine's zone, against Intl.
  s.setEnv(localEnv(new Date(1791581400000)));
  const local = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit" });
  const time = local.format(1791581400000).replace("\u202f", " ");
  assert.equal(((s.finish().root as ComponentNode).props.v as string[])[1], time);
  s.free();
  lib.free();
});

test("errors carry the code and message, and leave the instance usable", () => {
  assert.throws(() => genui.library("{"), (e: unknown) => e instanceof GenuiError && e.code === ErrorCode.json);
  assert.throws(
    () => genui.library({ root: "Nope", components: {} }),
    (e: unknown) => e instanceof GenuiError && e.code === ErrorCode.library && e.message.length > 0,
  );
  const lib = genui.library(librarySpec);
  assert.throws(() => lib.render("root = Stack([])\0"), { code: ErrorCode.invalidArgument });
  const s = lib.stream();
  assert.throws(() => s.push("x".repeat(600 * 1024)), { code: ErrorCode.limit });
  s.push(new Uint8Array([0xc3]));
  assert.throws(() => s.finish(), { code: ErrorCode.invalidArgument });
  s.free();
  s.free();
  assert.throws(() => s.render(), /freed/);
  lib.free();
  assert.equal(genui.validate(1, {}).result, "valid");
});

test("freeing the library before its stream is safe", () => {
  const lib = genui.library(librarySpec);
  const s = lib.stream();
  lib.free();
  s.push('root = Stack([])');
  assert.equal(s.finish().errors.length, 0);
  s.free();
});

test("memory stays flat across many calls", async () => {
  // A separate instance so other tests' allocations do not count.
  const { instance } = await WebAssembly.instantiate(wasm, {});
  const exports = instance.exports as unknown as { memory: WebAssembly.Memory };
  const g = new Genui(exports as never);
  const round = () => {
    const lib = g.library(librarySpec);
    const s = lib.stream();
    s.push('$v = 1\nroot = Stack([t])\nt = Text("hello")');
    s.render();
    s.finish();
    s.free();
    const r = lib.stream();
    r.push('t = Query("q", {}, {})\nm = Mutation("w", {})\nroot = Stack([Button("Go", Action([@Run(m)]))])');
    r.finish();
    const due = r.toolCalls();
    r.toolResult(due.calls[0].id, { n: 1 });
    r.setField("f", "note", "x", "input");
    const d = r.dispatch("/props/children/0/props/action", { form: "f" });
    r.toolError(d.calls[0].id, "boom");
    r.invalidate("t");
    r.setEnv({ nowMs: 1, offsets: [[0, 0]], seed: 1 });
    try {
      r.dispatch("/nowhere");
    } catch {
      // expected: no action there
    }
    r.free();
    lib.prompt({ bindings: true });
    lib.render("root = Stack([");
    lib.repairPrompt("root = Stack([a])\na = 1 2");
    try {
      lib.render("x\0");
    } catch {
      // expected: refused before it reaches the module
    }
    try {
      g.library("{");
    } catch {
      // expected: an error message read back through genui_last_error
    }
    lib.free();
  };
  for (let i = 0; i < 50; i++) round();
  const before = exports.memory.buffer.byteLength;
  for (let i = 0; i < 2000; i++) round();
  assert.equal(exports.memory.buffer.byteLength, before, "memory grew: something is not freed");
});

test("runtime: queries, a mutation that suspends an action, form state", () => {
  const lib = genui.library(librarySpec);
  const s = lib.stream();
  try {
    s.push(
      '$title = "Bug"\nt = Query("list", {}, {n: 0})\nm = Mutation("create", {title: $title})\n' +
        'root = Stack([Metric("N", t.n), Form("f", [Input("note", "Note")]), ' +
        'Button("Go", Action([@Run(m), @Set($title, m.data.title), @ToAssistant("Done")]))])',
    );
    assert.deepEqual(s.toolCalls().calls, [], "nothing runs before finish");
    s.finish();
    const due = s.toolCalls();
    assert.equal(due.calls.length, 1);
    assert.equal(due.calls[0].kind, "query");
    assert.equal(due.queries.t.loading, true);
    s.toolResult(due.calls[0].id, { n: 4 });
    const root = s.finish().root;
    assert.ok(root && isComponent(root));
    assert.equal(s.finish().state.$title, "Bug");

    s.setField("f", "note", "hi", "input");
    const pointer = "/props/children/2/props/action";
    const started = s.dispatch(pointer, { form: "f" });
    assert.deepEqual(started.events, []);
    assert.equal(started.calls[0].kind, "mutation");
    assert.deepEqual(started.calls[0].args, { title: "Bug" });
    // A second click while the mutation runs is refused.
    assert.equal(s.dispatch(pointer, { form: "f" }).errors.length, 1);
    const done = s.toolResult(started.calls[0].id, { title: "Fixed" });
    assert.equal(done.events.length, 1);
    assert.equal(done.events[0].humanFriendlyMessage, "Done");
    assert.equal(done.events[0].formName, "f");
    assert.deepEqual(done.events[0].formState, {
      f: { note: { value: "hi", componentType: "input" } },
    });
    assert.equal(s.finish().state.$title, "Fixed", "@Set read the mutation's data");

    const label = s.dispatch(null, { label: "Hello" });
    assert.equal(label.events[0].type, "continue_conversation");
    assert.equal(label.events[0].humanFriendlyMessage, "Hello");

    s.invalidate("t");
    assert.equal(s.toolCalls().queries.t.refetching, true);
    const failed = s.toolError(due.calls[0].id + 100, "ignored");
    assert.deepEqual(failed.events, []);

    assert.throws(
      () => s.dispatch("/props/children/0"),
      (e: unknown) => e instanceof GenuiError && e.code === ErrorCode.invalidArgument,
    );
    assert.throws(() => s.toolResult(-1, null), GenuiError);
  } finally {
    s.free();
    lib.free();
  }
});

test("genui_alloc returns 8-aligned buffers", async () => {
  // Out-parameter slots are written as pointers, so every buffer must be pointer-aligned.
  // Rust's wasm allocator already returned 8-aligned blocks when genui_alloc asked for
  // alignment 1, so this guards the promise; it passed before the fix too.
  const { instance } = await WebAssembly.instantiate(wasm, {});
  const x = instance.exports as unknown as {
    genui_alloc(len: number): number;
    genui_dealloc(ptr: number, len: number): void;
  };
  const taken: number[][] = [];
  for (const len of [0, 1, 3, 4, 5, 7, 9, 17, 33, 100]) {
    const ptr = x.genui_alloc(len) >>> 0;
    assert.notEqual(ptr, 0);
    assert.equal(ptr % 8, 0, `len ${len} gave ${ptr}`);
    taken.push([ptr, len]);
  }
  for (const [ptr, len] of taken) x.genui_dealloc(ptr, len);
});

// Level 2 (interactions.json), ported from `interactions` in crates/genui-lang/tests/
// conformance.rs. The Rust harness finds a clicked or typed component through the parsed
// statement (its type and first argument). The bindings have no parser API, so this reads
// the statement line from input.oui instead (`id = Button("Label"`), which every level 2
// fixture satisfies, and takes the first argument's prop name from the library's
// `schema.$defs[type].properties` key order, as `Library` does.
const libraryJson = JSON.parse(librarySpec) as {
  schema: { $defs: { [type: string]: { properties?: { [prop: string]: Json } } } };
};
type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Obj = { [key: string]: Json };

interface Located {
  pointer: string;
  form: string | null;
  props: Obj;
}

function locate(id: string, input: string, root: Json): Located | null {
  const esc = id.replace(/[$]/g, "\\$&");
  const m = new RegExp(`^${esc}\\s*=\\s*([A-Za-z_]\\w*)\\(\\s*("(?:[^"\\\\]|\\\\.)*")`, "m").exec(input);
  if (!m) return null;
  const type = m[1];
  const first = JSON.parse(m[2]) as string;
  const props = libraryJson.schema.$defs[type]?.properties;
  if (!props) return null;
  const key = Object.keys(props)[0];
  const walk = (v: Json, ptr: string, form: string | null): Located | null => {
    if (Array.isArray(v)) {
      for (let i = 0; i < v.length; i++) {
        const r = walk(v[i], `${ptr}/${i}`, form);
        if (r) return r;
      }
      return null;
    }
    if (v === null || typeof v !== "object") return null;
    if (typeof v.type !== "string" || !("props" in v)) return null;
    const p = v.props as Obj;
    if (v.type === type && p[key] === first) return { pointer: ptr, form, props: p };
    const inner = v.type === "Form" ? (typeof p.name === "string" ? p.name : null) : form;
    for (const [k, x] of Object.entries(p)) {
      const r = walk(x, `${ptr}/props/${k}`, inner);
      if (r) return r;
    }
    return null;
  };
  return walk(root, "", null);
}

/** Replays one case; returns the differences (empty when it conforms). */
function replay(input: string, c: Obj): string[] {
  const list = (c.interactions ?? []) as Obj[];
  const expected = c.expected as Obj;
  const tools = new Map<string, Json>();
  const calls: Obj[] = [];
  const events: Obj[] = [];
  const diffs: string[] = [];
  const lib = genui.library(librarySpec);
  const s = lib.stream();
  // Answers due calls depth first, as the Rust harness does: each answer's new calls run
  // before the next pending one.
  const pump = (due: ToolCall[]) => {
    const pending = [...due].reverse();
    let call: ToolCall | undefined;
    while ((call = pending.pop())) {
      let d: Dispatch;
      if (tools.has(call.tool)) {
        const entry = { tool: call.tool, args: call.args };
        // Consecutive identical calls count once.
        if (!isDeepStrictEqual(calls.at(-1), entry)) calls.push(entry);
        d = s.toolResult(call.id, tools.get(call.tool)!);
      } else {
        d = s.toolError(call.id, `tool-not-found: no tool \`${call.tool}\``);
      }
      events.push(...(d.events as unknown as Obj[]));
      pending.push(...[...d.calls].reverse());
    }
  };
  try {
    // `tool` interactions before the first user interaction apply before mount.
    let first = list.findIndex((i) => !("tool" in i));
    if (first < 0) first = list.length;
    for (const i of list.slice(0, first)) tools.set(i.tool as string, i.result);
    s.push(input);
    s.finish();
    pump(s.toolCalls().calls);

    for (const i of list.slice(first)) {
      const root = s.finish().root as Json;
      if ("tool" in i) {
        tools.set(i.tool as string, i.result);
      } else if (typeof i.click === "string") {
        const at = locate(i.click, input, root);
        if (!at) {
          diffs.push(`click: \`${i.click}\` is not rendered`);
          continue;
        }
        const label = typeof at.props.label === "string" ? at.props.label : "";
        const pointer = "action" in at.props ? `${at.pointer}/props/action` : null;
        try {
          const d = s.dispatch(pointer, { form: at.form ?? undefined, label });
          events.push(...(d.events as unknown as Obj[]));
          pump(d.calls);
        } catch (e) {
          diffs.push(`click \`${i.click}\`: ${e}`);
        }
      } else if (Array.isArray(i.type)) {
        const [id, text] = i.type as [string, Json];
        const at = locate(id, input, root);
        if (!at) {
          diffs.push(`type: \`${id}\` is not rendered`);
          continue;
        }
        const value = at.props.value;
        const binding =
          value !== null && typeof value === "object" && !Array.isArray(value) ? value.$binding : undefined;
        if (typeof binding === "string") {
          s.setState(binding, text);
        } else {
          const name = typeof at.props.name === "string" ? at.props.name : "";
          s.setField(at.form, name, text, "input");
        }
        pump(s.toolCalls().calls);
      }
    }

    // Events in order, each on the keys it lists; `"formName": null` is absent or null.
    const want = (expected.events ?? []) as Obj[];
    const same =
      want.length === events.length &&
      want.every((w, n) => Object.entries(w).every(([k, v]) => isDeepStrictEqual(events[n][k] ?? null, v)));
    if (!same) diffs.push(`events: expected ${JSON.stringify(want)}, got ${JSON.stringify(events)}`);
    if (expected.state) {
      const state = s.finish().state as Obj;
      for (const [k, v] of Object.entries(expected.state as Obj)) {
        const got = state[k] ?? null;
        if (!isDeepStrictEqual(got, v)) diffs.push(`state ${k}: expected ${JSON.stringify(v)}, got ${JSON.stringify(got)}`);
      }
    }
    if ("toolCalls" in expected && !isDeepStrictEqual(expected.toolCalls, calls)) {
      diffs.push(`toolCalls: expected ${JSON.stringify(expected.toolCalls)}, got ${JSON.stringify(calls)}`);
    }
  } finally {
    s.free();
    lib.free();
  }
  return diffs;
}

function interactionCases(): { where: string; input: string; c: Obj }[] {
  const out = [];
  for (const area of readdirSync(join(fixtures, "1.0"), { withFileTypes: true })) {
    if (!area.isDirectory()) continue;
    for (const name of readdirSync(join(fixtures, "1.0", area.name)).sort()) {
      const dir = join(fixtures, "1.0", area.name, name);
      const file = join(dir, "interactions.json");
      if (!existsSync(file)) continue;
      out.push({
        where: `${area.name}/${name}`,
        input: readFileSync(join(dir, "input.oui"), "utf8"),
        c: JSON.parse(readFileSync(file, "utf8")) as Obj,
      });
    }
  }
  return out;
}

test("conformance level 2: every interactions.json case replays as expected", () => {
  const cases = interactionCases();
  for (const { where, input, c } of cases) {
    assert.deepEqual(replay(input, c), [], where);
  }
  assert.equal(cases.length, 12);
});

test("conformance level 2: the replay reports a changed expectation", () => {
  const cases = new Map(interactionCases().map((x) => [x.where, x]));
  const set = (o: Obj, path: (string | number)[], v: Json) => {
    let at: Json = o;
    for (const k of path.slice(0, -1)) at = (at as Obj)[k as string];
    (at as Obj)[path.at(-1) as string] = v;
  };
  const q = cases.get("actions/006-query-rerun-on-state")!;
  for (const [path, wrong] of [
    [["expected", "state", "$status"], "open"],
    [["expected", "toolCalls", 1, "args", "status"], "open"],
    [["expected", "events"], [{ type: "open_url" }]],
  ] as [(string | number)[], Json][]) {
    const c = structuredClone(q.c);
    set(c, path, wrong);
    assert.notDeepEqual(replay(q.input, c), [], `${path.join("/")} change not detected`);
  }
  const f = cases.get("state/003-form-scope")!;
  const c = structuredClone(f.c);
  set(c, ["expected", "events", 0, "formName"], null);
  assert.notDeepEqual(replay(f.input, c), [], "formName change not detected");
});
