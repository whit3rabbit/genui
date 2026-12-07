// Runs against genui_ffi.wasm built by build-wasm.sh (`npm test` builds it first).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

import { ErrorCode, Genui, GenuiError, isAction, isComponent, loadGenui } from "../src/index.ts";

const here = fileURLToPath(new URL(".", import.meta.url));
const wasmPath = join(here, "../genui_ffi.wasm");
const fixtures = join(here, "../../../crates/genui-lang/tests/fixtures");
const wasm = readFileSync(wasmPath);
const librarySpec = readFileSync(join(fixtures, "1.0/library.json"), "utf8");

const genui = await loadGenui(wasm);

test("ABI version and a module that imports nothing", () => {
  assert.equal(genui.abiVersion(), 1);
  const module = new WebAssembly.Module(wasm);
  assert.deepEqual(WebAssembly.Module.imports(module), []);
});

// Level 1 program cases: input.oui + expected.json. Streaming, editing and validation
// cases need chunks, a patch or rules, and are covered by the Rust suite; cases that call
// the fixture's custom function @Upper need a host function the C ABI does not offer yet.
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
      if (text.includes("@Upper")) continue;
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
    try {
      r.dispatch("/nowhere");
    } catch {
      // expected: no action there
    }
    r.free();
    lib.prompt({ bindings: true });
    lib.render("root = Stack([");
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
