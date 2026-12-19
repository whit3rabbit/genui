// The CopilotKit adapter, against the real module. No React and no CopilotKit here: the
// component in docs/COPILOTKIT.md is the host's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { Genui, isComponent, loadGenui } from "../src/index.ts";
import type { HostEvent, Json, Library } from "../src/index.ts";
import {
  GENUI_TOOL_NAME,
  GenuiReply,
  agentContext,
  checkProgram,
  promptText,
} from "../src/copilotkit.ts";
import type { GenuiHost } from "../src/copilotkit.ts";

const wasm = readFileSync(new URL("../genui_ffi.wasm", import.meta.url));
const librarySpec = readFileSync(
  new URL("../../../crates/genui-lang/tests/fixtures/1.0/library.json", import.meta.url),
  "utf8",
);
const lib = (await loadGenui(wasm)).library(librarySpec);

/** A host that records what it was asked. */
function recorder(extra: Partial<GenuiHost> = {}) {
  const prompts: string[] = [];
  const links: string[] = [];
  const events: HostEvent[] = [];
  const host: GenuiHost = {
    sendPrompt: (text) => void prompts.push(text),
    openLink: (url) => void links.push(url),
    onEvent: (e) => void events.push(e),
    ...extra,
  };
  return { host, prompts, links, events };
}

function finished(program: string, host: GenuiHost, on: Library = lib): GenuiReply {
  const reply = new GenuiReply(on, host);
  reply.update(program, true);
  return reply;
}

/** Lets promises that are already resolved run. */
const settle = () => new Promise((r) => setImmediate(r));

const child = (root: Json, i: number) => {
  assert.ok(isComponent(root));
  return (root.props.children as Json[])[i] as { type: string; props: { [p: string]: Json } };
};

test("every prefix streams to the same result as a batch render", (t) => {
  // Frames by hand, so each prefix is drawn and not throttled away.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const program =
    '$n = 1\nroot = Stack([title, Button("Go", Action([@Set($n, 2)]))])\n' +
    'title = Text("Caf\u00e9 \u{1f600} say \\"hi\\" " + $n)';
  const batch = lib.render(program);
  const reply = new GenuiReply(lib, recorder().host);
  // Code units, not characters: one prefix ends between the emoji's two surrogates.
  for (let i = 0; i <= program.length; i++) {
    reply.update(program.slice(0, i), false);
    t.mock.timers.tick(10_000);
    assert.equal(reply.getSnapshot().error, null, `prefix ${i}`);
    assert.equal(reply.getSnapshot().interactive, false);
    assert.deepEqual(reply.getSnapshot().root, lib.render(program.slice(0, i), false).root);
  }
  reply.update(program, true);
  const done = reply.getSnapshot();
  assert.deepEqual(done.root, batch.root);
  assert.deepEqual(done.state, batch.state);
  assert.deepEqual(done.errors, []);
  assert.equal(done.interactive, true);
  reply.free();
});

test("text that shrinks or goes missing keeps a valid frame", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const reply = new GenuiReply(lib, recorder().host);
  const step = (program: unknown) => {
    reply.update(program, false);
    t.mock.timers.tick(10_000);
    return reply.getSnapshot();
  };
  assert.equal(step(undefined).root, null);
  assert.equal(child(step('root = Stack([Text("Hello')!.root, 0).props.text, "Hello");
  const kept = step(undefined);
  assert.equal(child(kept.root, 0).props.text, "Hello");
  assert.equal(child(step('root = Stack([Text("Hel').root, 0).props.text, "Hel");
  // Finished without a usable argument: an error entry, not a throw.
  reply.update(undefined, true);
  assert.equal(reply.getSnapshot().errors[0].code, "no-root");
  reply.free();
});

test("frames are throttled by cost and the final one is never skipped", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let now = 0;
  t.mock.method(performance, "now", () => now);
  let renders = 0;
  const slow = Object.create(lib, {
    render: {
      value: (text: string, final: boolean) => {
        renders += 1;
        now += 100; // each render costs 100 ms
        return lib.render(text, final);
      },
    },
    stream: { value: () => lib.stream() },
  }) as Library;
  const reply = new GenuiReply(slow, recorder().host);
  reply.update('root = Stack([Text("a', false);
  assert.equal(renders, 1, "the first text draws at once");
  for (const c of ["ab", "abc", "abcd"]) reply.update(`root = Stack([Text("${c}`, false);
  t.mock.timers.tick(399);
  assert.equal(renders, 1, "waits four times the last render");
  t.mock.timers.tick(1);
  assert.equal(renders, 2);
  assert.equal(child(reply.getSnapshot().root, 0).props.text, "abcd", "and draws the latest");
  now += 1;
  reply.update('root = Stack([Text("abcde', false);
  reply.update('root = Stack([Text("done")])', true);
  assert.equal(child(reply.getSnapshot().root, 0).props.text, "done");
  t.mock.timers.tick(10_000);
  assert.equal(renders, 2, "the pending frame was cancelled");
  assert.equal(child(reply.getSnapshot().root, 0).props.text, "done");
  reply.free();
});

test("the snapshot is stable between changes and listeners hear each change", () => {
  const reply = new GenuiReply(lib, recorder().host);
  let heard = 0;
  const off = reply.subscribe(() => (heard += 1));
  reply.update('$n = "a"\nroot = Stack([Text($n)])', true);
  assert.ok(heard > 0);
  const before = reply.getSnapshot();
  heard = 0;
  // React calls update on every render; the same arguments change nothing.
  reply.update('$n = "a"\nroot = Stack([Text($n)])', true);
  reply.update("root = Stack([])", false);
  assert.equal(reply.getSnapshot(), before);
  assert.equal(heard, 0);
  off();
  reply.setState("$n", "b");
  assert.equal(heard, 0);
  assert.equal(child(reply.getSnapshot().root, 0).props.text, "b");
  reply.free();
});

test("input before the program is complete is ignored", () => {
  const { host, prompts } = recorder();
  const reply = new GenuiReply(lib, host);
  reply.update('root = Stack([Button("Go", @ToAssistant("hi"))])', false);
  reply.dispatch("/props/children/0/props/action");
  reply.setState("$x", 1);
  assert.deepEqual(prompts, []);
  assert.equal(reply.getSnapshot().error, null);
  reply.free();
});

test("a click sends state and form values the user can read", async () => {
  const { host, prompts } = recorder();
  const reply = finished(
    '$plan = "free"\nroot = Stack([' +
      'Button("Pro", Action([@Set($plan, "pro"), @ToAssistant("Chosen", {id: 7})])), ' +
      'Form("trip", [Input("city", "City"), Button("Plan", @ToAssistant("Plan it"))])])',
    host,
  );
  reply.dispatch("/props/children/0/props/action");
  reply.setField("trip", "city", "Oslo", "Input");
  reply.dispatch("/props/children/1/props/children/1/props/action", { form: "trip" });
  await settle();
  assert.equal(reply.getSnapshot().state.$plan, "pro");
  // The message is evaluated at the click (only @Set waits for its turn); the values are after.
  assert.match(prompts[0], /^Chosen\n\nContext: \{"id":7\}\n\nValues: \{"\$plan":"pro"\}$/);
  assert.equal(prompts[1], 'Plan it\n\nValues: {"trip":{"city":"Oslo"}}');
  reply.free();
});

test("promptText unwraps fields only and keeps $variables", () => {
  const event = (formState: HostEvent["formState"]): HostEvent => ({
    type: "continue_conversation",
    humanFriendlyMessage: "Go",
    params: {},
    formState,
  });
  assert.equal(promptText(event({})), "Go");
  const row = { value: 1, componentType: "x" };
  assert.equal(
    promptText(event({ $row: row, note: { value: "n", componentType: "Input" } })),
    `Go\n\nValues: {"$row":${JSON.stringify(row)},"note":"n"}`,
  );
});

test("links open only over https", async () => {
  for (const [url, opens] of [
    ["https://example.com/a", true],
    ["http://example.com/", false],
    ["javascript:alert(1)", false],
    ["/relative", false],
  ] as const) {
    const { host, links } = recorder();
    const reply = finished(`root = Stack([Button("Go", @OpenUrl("${url}"))])`, host);
    reply.dispatch("/props/children/0/props/action");
    await settle();
    assert.deepEqual(links, opens ? [url] : [], url);
    assert.equal(reply.getSnapshot().error === null, opens, url);
    reply.free();
  }
});

test("a link opens inside the click, even after a prompt that stays pending", () => {
  const { host, links } = recorder({ sendPrompt: () => new Promise(() => {}) });
  const reply = finished(
    'root = Stack([Button("Go", Action([@ToAssistant("a"), @OpenUrl("https://example.com/")]))])',
    host,
  );
  reply.dispatch("/props/children/0/props/action");
  assert.deepEqual(links, ["https://example.com/"], "no await before openLink");
  reply.free();
});

test("queries and mutations reach only their own allowlist", async () => {
  const ran: string[] = [];
  const tool = (name: string, result: Json) => (args: Json) => {
    ran.push(`${name} ${JSON.stringify(args)}`);
    return result;
  };
  const { host, prompts } = recorder({
    queries: { list: tool("list", { n: 3 }) },
    mutations: { wipe: tool("wipe", { ok: "yes" }) },
  });
  const reply = finished(
    '$ok = ""\na = Query("list", {q: 1}, {n: 0})\nb = Query("wipe", {}, {n: 1})\n' +
      'c = Query("constructor", {}, {n: 2})\nd = Query("nope", {}, {n: 4})\n' +
      'm = Mutation("wipe", {all: true})\nx = Mutation("list", {})\n' +
      'root = Stack([Metric("a", a.n), Metric("b", b.n), Metric("c", c.n), Metric("d", d.n), ' +
      'Button("Go", Action([@Run(m), @Set($ok, m.data.ok), @ToAssistant("Wiped")])), ' +
      'Button("No", Action([@Run(x), @ToAssistant("never")]))])',
    host,
  );
  assert.equal(child(reply.getSnapshot().root, 0).props.value, 0, "defaults first");
  await settle();
  assert.deepEqual(ran, ['list {"q":1}'], "no query reaches a mutation's tool");
  const snap = reply.getSnapshot();
  assert.deepEqual([0, 1, 2, 3].map((i) => child(snap.root, i).props.value), [3, 1, 2, 4]);
  for (const name of ["b", "c", "d"]) assert.match(snap.queries[name].error ?? "", /not-found/);
  assert.equal(snap.queries.a.error, null);

  reply.dispatch("/props/children/4/props/action");
  await settle();
  assert.equal(ran[1], 'wipe {"all":true}');
  assert.equal(prompts[0], 'Wiped\n\nValues: {"$ok":"yes"}');
  reply.dispatch("/props/children/5/props/action");
  await settle();
  assert.equal(ran.length, 2, "a mutation does not reach a query's tool");
  assert.equal(prompts.length, 1, "a failed mutation stops its action");
  reply.free();
});

test("a tool that throws, or answers with something that is not JSON, fails its own call", async () => {
  const circular: { [k: string]: Json } = {};
  circular.self = circular;
  const { host } = recorder({
    queries: {
      rejects: () => Promise.reject(new Error("offline")),
      throws: () => {
        throw new Error("bad");
      },
      circular: () => circular,
      nothing: () => undefined as unknown as Json,
    },
  });
  const reply = finished(
    'a = Query("rejects", {}, 1)\nb = Query("throws", {}, 1)\nc = Query("circular", {}, 1)\n' +
      'd = Query("nothing", {}, 1)\nroot = Stack([Metric("a", a), Metric("b", b), Metric("c", c), Metric("d", d)])',
    host,
  );
  await settle();
  const { queries } = reply.getSnapshot();
  assert.match(queries.a.error ?? "", /offline/);
  assert.match(queries.b.error ?? "", /bad/);
  assert.notEqual(queries.c.error, null);
  assert.equal(queries.d.error, null);
  reply.free();
});

test("host failures land in the snapshot and the next click clears them", async () => {
  let busy = true;
  const { host, events } = recorder({
    sendPrompt: () => (busy ? Promise.reject(new Error("the agent is busy")) : undefined),
  });
  const program =
    'root = Stack([Button("Go", @ToAssistant("hi")), Button("Copy", @CopyToClipboard("x"))])';
  const reply = finished(program, host);
  reply.dispatch("/props/children/0/props/action");
  await settle();
  assert.equal(reply.getSnapshot().error, "the agent is busy");
  busy = false;
  reply.dispatch("/props/children/0/props/action");
  await settle();
  assert.equal(reply.getSnapshot().error, null);
  reply.dispatch("/props/children/1/props/action");
  assert.equal(events[0].type, "CopyToClipboard");
  // A pointer from an older tree is an error to show, not a throw into the click handler.
  reply.dispatch("/props/children/9/props/action");
  assert.notEqual(reply.getSnapshot().error, null);
  reply.free();

  const bare = finished(program, { sendPrompt() {}, openLink() {} });
  bare.dispatch("/props/children/1/props/action");
  assert.match(bare.getSnapshot().error ?? "", /CopyToClipboard/);
  bare.free();
});

test("text genui refuses is an error in the snapshot", () => {
  const reply = new GenuiReply(lib, recorder().host);
  reply.update("root = Stack([])\0", false);
  assert.match(reply.getSnapshot().error ?? "", /NUL/i);
  reply.update("x".repeat(600 * 1024), true);
  assert.notEqual(reply.getSnapshot().error, null);
  assert.equal(reply.getSnapshot().interactive, false);
  reply.free();
});

test("free is safe with a frame or a tool call pending", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const streaming = new GenuiReply(lib, recorder().host);
  streaming.update("root = Stack([", false);
  streaming.update('root = Stack([Text("a")', false);
  streaming.free();
  t.mock.timers.tick(10_000);

  let answer: (v: Json) => void = () => {};
  const { host } = recorder({ queries: { slow: () => new Promise<Json>((r) => (answer = r)) } });
  const reply = finished('q = Query("slow", {}, 0)\nroot = Stack([Metric("q", q)])', host);
  const last = reply.getSnapshot();
  reply.free();
  reply.free();
  answer(5);
  await settle();
  reply.dispatch("/props/children/0/props/action");
  reply.update("root = Stack([])", true);
  assert.equal(reply.getSnapshot(), last);
});

test("checkProgram tells the model what to repair", () => {
  assert.equal(checkProgram(lib, 'root = Stack([Text("ok")])'), "UI generated");
  const report = (program: unknown) => {
    const r = JSON.parse(checkProgram(lib, program));
    assert.equal(r.status, "error");
    assert.match(r.instruction, new RegExp(GENUI_TOOL_NAME));
    return r;
  };
  assert.equal(report('root = Stack([Nope("x")])').errors[0].code, "unknown-component");
  assert.deepEqual(report("root = Stack([missing])").undefinedNames, ["missing"]);
  assert.equal(report('root = Stack([Text("cut').incomplete, true);
  assert.match(report(undefined).errors[0].message, /string/);
  assert.match(report("root = Stack([])\0").errors[0].message, /NUL/i);
  const many = report(`root = Stack([${Array(50).fill('Nope("x")').join(", ")}])`);
  assert.equal(many.errors.length, 20);
  assert.equal(many.moreErrors, 30);
});

test("agentContext names the tool and drops the whole-response rule", () => {
  const { description, value } = agentContext(lib, { bindings: true });
  assert.match(description, /renderGenui/);
  assert.match(value, /`program` argument/);
  assert.doesNotMatch(value, /ENTIRE response/);
  assert.match(value, /Stack\(/);
  assert.match(agentContext(lib, { preamble: "Mine." }).value, /^Mine\./);
});

test("memory stays flat over many replies", async () => {
  // A separate instance so other tests' allocations do not count.
  const { instance } = await WebAssembly.instantiate(wasm, {});
  const exports = instance.exports as unknown as { memory: WebAssembly.Memory };
  const own = new Genui(exports as never).library(librarySpec);
  const { host } = recorder({ queries: { list: () => ({ n: 1 }) } });
  const program =
    '$v = 1\nq = Query("list", {}, {n: 0})\n' +
    'root = Stack([Metric("n", q.n), Button("Go", Action([@Set($v, 2), @ToAssistant("x")]))])';
  const round = async () => {
    const reply = new GenuiReply(own, host);
    reply.update(program.slice(0, 40), false);
    reply.update(program, true);
    await null;
    await null;
    reply.setState("$v", 3);
    reply.dispatch("/props/children/1/props/action");
    reply.free();
    const refused = new GenuiReply(own, host);
    refused.update("x".repeat(600 * 1024), true);
    refused.free();
  };
  for (let i = 0; i < 50; i++) await round();
  const before = exports.memory.buffer.byteLength;
  for (let i = 0; i < 1000; i++) await round();
  assert.equal(exports.memory.buffer.byteLength, before, "memory grew: something is not freed");
});
