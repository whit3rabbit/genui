# TypeScript and JavaScript hosts

`bindings/typescript` runs genui in JavaScript: the C ABI compiled to WebAssembly (`genui_ffi.wasm`) plus a small TypeScript wrapper (`src/index.ts`) and the JSON types (`src/types.ts`). It works in Node, browsers, Web Workers and bundled apps. A webview that renders what a Rust backend parsed (Tauri) needs only the types.

Related docs:
- [API reference](https://whit3rabbit.github.io/genui/api.html): every JSON shape (library spec, render result, summary tree, error codes, prompt options).
- [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html): the raw module, its exports, the memory protocol, building, non-JS hosts.
- [Architecture](https://whit3rabbit.github.io/genui/architecture.html): how streaming, state and limits work inside.
- [Testing](https://whit3rabbit.github.io/genui/testing.html): all test suites and CI.

## 1. What to use

| Host | Use |
| --- | --- |
| Node server | `loadGenui` with the file's bytes |
| Browser page, CSP allows `'wasm-unsafe-eval'` | `loadGenui`, best inside a Web Worker |
| Browser page, CSP forbids WebAssembly | Parse on the server (Node or Rust), send the JSON, type it with `genui/types` |
| Tauri webview | Parse in Rust (`genui-lang`, see [Rust](https://whit3rabbit.github.io/genui/rust.html)), type the event payload with `genui/types` |

The module imports nothing: no network, files, timers, or page access. `test/genui.test.ts` checks that `WebAssembly.Module.imports` is empty.

## 2. Getting the module

### Build

```bash
rustup target add wasm32-unknown-unknown
cd bindings/typescript
sh build-wasm.sh          # or: npm run build:wasm
```

`build-wasm.sh` runs `cargo rustc -p genui-ffi --lib --profile wasm --target wasm32-unknown-unknown --crate-type cdylib` from the workspace root and copies the result to `bindings/typescript/genui_ffi.wasm` (git-ignored, about 1.6 MiB). The `wasm` profile in the root `Cargo.toml` is size-optimised with LTO and `panic = "abort"`. Details of the build and the exports: [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html).

### The package today

`bindings/typescript/package.json`:
- is `"private": true`. Nothing is on npm. Depend on it by path (a workspace, `file:` dependency, or a copy).
- exports TypeScript sources, not compiled JavaScript:

| Specifier | File |
| --- | --- |
| `genui` | `./src/index.ts` (the wrapper; re-exports everything in `types.ts`) |
| `genui/types` | `./src/types.ts` (types and guards only, no wasm) |
| `genui/copilotkit` | `./src/copilotkit.ts` (genui as a CopilotKit tool, [CopilotKit](https://whit3rabbit.github.io/genui/copilotkit.html)) |
| `genui/genui_ffi.wasm` | `./genui_ffi.wasm` |
| `genui/intelligent-ui.json` | Optional [Intelligent UI library](https://whit3rabbit.github.io/genui/wasm.html#component-library) with 50 components and 59 functions |

What that means for a consumer:
- **Node** 22.18 or later runs the `.ts` files directly (type stripping, `engines` in `package.json`). Node refuses to strip types under `node_modules`, so a copy inside `node_modules` will not load. A symlink (what `npm install <path>` and workspaces create) works, because Node resolves it to the real path. Checked with a symlink on Node 22.22.
- **Bundlers** (Vite, esbuild, webpack with a TS loader) compile the `.ts` like your own code. Next.js with Turbopack is the exception to the symlink advice above: it needs a copied `file:` install ([Next.js installation](https://whit3rabbit.github.io/genui/copilotkit.html#2-install-nextjs)).
- **`tsc`** type-checks the package's `.ts` files with your settings. It needs `allowImportingTsExtensions` (the sources import `./types.ts`; without it you get TS5097), and `Symbol.dispose` in your `lib` (`esnext.disposable`, or `@types/node` that declares it; without it you get TS2550). It also needs `dom` in your `lib` for `WebAssembly` and `BufferSource`, even in a Node project with `@types/node` 22 (without it, TS2503 and TS2304). Both `moduleResolution: "nodenext"` and `"bundler"` pass. `src/` uses only erasable syntax, so `erasableSyntaxOnly` consumers are fine.

## 3. Loading

`loadGenui(source)` takes the bytes (`BufferSource`) or a compiled `WebAssembly.Module` and returns a `Genui`. Each call creates an independent instance with its own memory. It throws `GenuiError` (`invalidArgument`) when the module's ABI version is not the one the wrapper expects (`ABI_VERSION`, 2).

### Node

```ts
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { loadGenui } from "genui";

// The package exports the file as "genui/genui_ffi.wasm"; resolve it to a path.
const require = createRequire(import.meta.url);
const wasmPath = require.resolve("genui/genui_ffi.wasm");
export const genui = await loadGenui(await readFile(wasmPath));
```

Load once per process and reuse the instance. An instance is single-threaded: in `worker_threads`, each thread loads its own.

### Browser

```ts
import { loadGenui, type Genui } from "genui";

export async function loadInBrowser(url: string | URL): Promise<Genui> {
  // compileStreaming needs the server to send Content-Type: application/wasm.
  const module = await WebAssembly.compileStreaming(fetch(url));
  return loadGenui(module);
}

// Same result without streaming compilation (any Content-Type):
export async function loadFromBytes(url: string | URL): Promise<Genui> {
  const bytes = await (await fetch(url)).arrayBuffer();
  return loadGenui(bytes);
}
```

`loadGenui` with bytes calls `WebAssembly.compile`, not the streaming variant, so pass a `Module` from `compileStreaming` when you can. A `WebAssembly.Module` can be posted to a worker, so a page can compile once and let each worker instantiate it.

### With a bundler

Get a URL for the file and use one of the loaders above. With Vite, the `?url` suffix gives the served URL:

```ts
import wasmUrl from "genui/genui_ffi.wasm?url";
const genui = await loadInBrowser(wasmUrl);
```

Resolving `?url` through the package's `exports` entry has not been tried in this repo. If your bundler does not resolve it, copy `genui_ffi.wasm` into your static folder (Vite's `public/`) and fetch it by path. Vite's `?init` import is not a fit: it returns an `Instance`, and `loadGenui` takes a `Module` or bytes. TypeScript needs `vite/client` types (or a `declare module "*?url"`) for the import to type-check.

### In a Web Worker (recommended for long replies)

Every `render()` re-parses the whole reply (see [Architecture](https://whit3rabbit.github.io/genui/architecture.html)), so frame cost grows with the reply. Up to the 512 KiB limit that can take noticeable time on the main thread. In a worker it never blocks input or paint. The worker owns the instance; the page sends text in and gets `RenderResult` JSON back (structured clone).

The message types, shared by both sides:

```ts
import type { Json, LibrarySpec, RenderResult } from "genui/types";

/** Page to worker. */
export type ToWorker =
  | { kind: "start"; library: LibrarySpec | string }
  | { kind: "chunk"; text: string }
  | { kind: "end" }
  | { kind: "set"; name: string; value: Json };

/** Worker to page. */
export type FromWorker =
  | { kind: "frame"; result: RenderResult; final: boolean }
  | { kind: "error"; code: number; message: string };
```

The worker (`worker.ts`, a module worker):

```ts
/// <reference lib="webworker" />
import { GenuiError, loadGenui, type Genui, type Library, type Stream } from "genui";
import wasmUrl from "genui/genui_ffi.wasm?url";
import type { FromWorker, ToWorker } from "./worker-protocol.ts";

declare const self: DedicatedWorkerGlobalScope;
const send = (m: FromWorker) => self.postMessage(m);

const ready: Promise<Genui> = WebAssembly.compileStreaming(fetch(wasmUrl)).then(loadGenui);
let lib: Library | null = null;
let stream: Stream | null = null;
let done = false;
let queued = false;

function frame(): void {
  queued = false;
  if (stream) send({ kind: "frame", result: done ? stream.finish() : stream.render(), final: done });
}

function handle(genui: Genui, m: ToWorker): void {
  switch (m.kind) {
    case "start":
      stream?.free();
      lib?.free();
      lib = genui.library(m.library);
      stream = lib.stream();
      done = false;
      break;
    case "chunk":
      stream?.push(m.text);
      // A worker has no paint; one frame per ~16 ms is plenty for the page.
      if (!queued) { queued = true; setTimeout(frame, 16); }
      break;
    case "end":
      done = true;
      frame();
      break;
    case "set":
      stream?.setState(m.name, m.value);
      frame();
      break;
  }
}

// Messages are handled in order: a chunk never overtakes the "start" that loads the module.
let chain = Promise.resolve();
self.onmessage = (e: MessageEvent<ToWorker>) => {
  chain = chain.then(async () => {
    try {
      handle(await ready, e.data);
    } catch (err) {
      // Report and keep going: a throw here would reject the chain and drop every later message.
      const code = err instanceof GenuiError ? err.code : 0;
      send({ kind: "error", code, message: String(err instanceof Error ? err.message : err) });
    }
  });
};
```

The page:

```ts
const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
export const post = (m: ToWorker) => worker.postMessage(m);
worker.onmessage = (e: MessageEvent<FromWorker>) => {
  if (e.data.kind === "frame") draw(e.data.result);
  else console.error("genui", e.data.code, e.data.message);
};
```

The worker file is type-checked with `lib: ["es2022", "webworker", "esnext.disposable"]`, the page with `dom`: the two libs conflict in one program.

## 4. API

Everything below is exported from `genui` (`src/index.ts`). `genui/types` exports only the type declarations and the three guards.

### Functions and constants

| Export | What it does |
| --- | --- |
| `loadGenui(source: WebAssembly.Module \| BufferSource): Promise<Genui>` | Compiles if needed, instantiates with no imports, checks the ABI version |
| `ABI_VERSION` | `2`. Must equal `GENUI_ABI_VERSION` in `crates/genui-ffi/include/genui.h` |
| `ErrorCode` | `{ invalidArgument: 1, json: 2, library: 3, limit: 4, panic: 5 }` (a `const` object, not an enum) |
| `GenuiError` | `Error` subclass with `code: number` (one of `ErrorCode`) and the module's message |
| `isComponent`, `isAction`, `isBinding` | Shape guards for walking `root` (section 7) |
| Types | `Json`, `RenderResult`, `LangError`, `Diagnostic`, `ToolCall`, `ToolCalls`, `Dispatch`, `HostEvent`, `ComponentNode`, `ActionStep`, `ActionValue`, `Binding`, `ValidationResult`, `LibrarySpec`, `PromptOptions`, `ToolSpec`, `SignatureSpec`, `ComponentGroup`, `WasmSource` |

`Genui`, `Library` and `Stream` are exported classes. `new Genui(exports)` exists (the tests use it on a raw instance), but its parameter type is not exported; use `loadGenui`.

### `Genui`

| Method | Returns | Notes |
| --- | --- | --- |
| `library(spec: LibrarySpec \| string)` | `Library` | Object or JSON text. Throws `json` for bad JSON, `library` for a rejected spec. The core requires a `schema` key (`missing \`schema\``) |
| `merge(current: string, patch: string)` | `string` | Edit mode: the merged program text. Throws `limit` when either input passes 512 KiB |
| `validate(value: Json, rules: { [rule: string]: Json })` | `ValidationResult` | `valid`, `invalid` with `rule`, or `unchecked` (never treat as valid) |
| `abiVersion()` | `number` | The module's `genui_abi_version()` |

### `Library`

| Method | Returns | Notes |
| --- | --- | --- |
| `prompt(options?: PromptOptions)` | `string` | The system prompt, byte-identical to OpenUI lang-core's without `fence` or `builtinActions` |
| `render(text: string, isFinal = true)` | `RenderResult` | One-shot render. `isFinal: false` means an open last statement is not an error |
| `repairPrompt(text: string)` | `string \| null` | The message that asks the model to fix a finished reply, or `null` when there is nothing to fix |
| `stream()` | `Stream` | One stream per reply. The stream keeps the library alive |
| `free()` | `void` | Releases the handle. Safe twice |

### `Stream`

| Method | Returns | Notes |
| --- | --- | --- |
| `push(chunk: string \| Uint8Array)` | `void` | Appends text or raw UTF-8. A multi-byte character may be split across pushes. Invalid UTF-8 throws `invalidArgument`. Past 512 KiB in total throws `limit` and adds nothing |
| `render()` | `RenderResult` | Renders what was pushed so far (not final) |
| `finish()` | `RenderResult` | Renders as final and marks the reply ended. Throws `invalidArgument` if the bytes end inside a UTF-8 character |
| `setState(name: string, value: Json)` | `void` | User input. `name` includes the `$` and is `$` plus ASCII letters, digits or `_`; anything else throws `invalidArgument`. Program defaults never overwrite it |
| `setEnv(env: Env)` | `void` | The clock, zone and seed for `@Today`, `@FormatDate`, `@Random` and the other [built-in functions](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions). `localEnv()` builds it from this device |
| `toolCalls()` | `ToolCalls` | After `finish`: the queries due now, each returned once, and every query's fetch state |
| `toolResult(id: number, result: Json)`, `toolError(id: number, message: string)` | `Dispatch` | Answers a tool call. A mutation's answer resumes or stops the action that ran it |
| `dispatch(pointer: string \| null, { form?, label? })` | `Dispatch` | A click on the action at `pointer` in the last render's `root` |
| `invalidate(statement: string)` | `void` | Fetch that query again on the next `toolCalls` |
| `setField(form: string \| null, name: string, value: Json, componentType?: string)` | `void` | A form field the user changed; it arrives in each event's `formState` |
| `free()` | `void` | Releases the handle. Safe twice |

Stream lifecycle, from `crates/genui-lang/src/lib.rs` (`Stream`):
- After `finish()`, you can still call `setState` and then `finish()` (or `render()`) again to re-render the same reply. `finish()` again is the safer choice: it renders as final.
- A `push` after `finish()` starts a new reply and clears all state, including what `setState` wrote.

### `RenderResult`

`{ root, errors, unresolved, orphans, incomplete, state, diagnostics }`. `root` is the summary tree or `null`. Match errors on `code`; `message` and `hint` are written for the model, not the user. Full shapes in the [API reference](https://whit3rabbit.github.io/genui/api.html).

## 5. Errors, traps, freeing, limits

**Errors.** Every failing call throws `GenuiError`. Compare `e.code` with `ErrorCode`:

```ts
try {
  lib = genui.library(spec);
} catch (e) {
  if (e instanceof GenuiError && e.code === ErrorCode.library) showSpecProblem(e.message);
  else throw e;
}
```

An error from the module leaves the instance usable (the test "errors carry the code and message, and leave the instance usable"). Problems inside the reply (unknown component, missing argument, a limit hit while evaluating) are not exceptions: they are entries in `RenderResult.errors`.

**NUL characters.** A string argument containing `\0` (the reply text in `render`, the spec, `merge` inputs, prompt options, state names, and JSON values once stringified) is refused with `invalidArgument` before it reaches the module, because C would cut it there. It is never truncated. `Stream.push` takes a length, so a NUL there is passed through as text.

**Traps.** On wasm32 a Rust panic aborts: it is a `WebAssembly.RuntimeError`, not error code 5. The wrapper (`Core.run` in `src/index.ts`) catches it, marks the instance dead, and rethrows it as `GenuiError` with `code === ErrorCode.panic`. Every later call on that instance, and on every `Library` and `Stream` it made, throws `panic` again. `free()` on a dead instance does nothing. Recovery: drop all objects from it and call `loadGenui` again. A trap is a genui bug; report it with the input.

**Freeing.** Libraries and streams live in the module's memory, not the JavaScript heap.
- Call `free()` when done. There is no `FinalizationRegistry`, so a handle you forget is never freed. WebAssembly memory never shrinks either, so a leak lasts as long as the instance.
- `free()` twice is a no-op. Any other method on a freed object throws `GenuiError` (`invalidArgument`, message "... was freed"). One exception: `stream.push("")` returns early without checking.
- Freeing a library while its streams are open is safe: each stream holds its own reference.
- `Symbol.dispose` calls `free()`, so `using lib = genui.library(spec)` frees at the end of the block. Node 22's type stripping does not lower `using`: Node 22.22 fails with `SyntaxError: Unexpected identifier`. It works when `tsc` (target `es2022`) or a bundler compiles the file (checked with `tsc` output on Node 22.22). Elsewhere use `try { ... } finally { x.free(); }`.

**Limits.** A reply is at most 512 KiB (`MAX_SOURCE_BYTES`):

| Call | Past the limit |
| --- | --- |
| `Stream.push` | Throws `limit`; the chunk is not added, the stream stays usable |
| `Library.render` | Returns `root: null` and an error entry with `code: "limit-exceeded"` |
| `Genui.merge` | Throws `limit` |

Statements, nesting, evaluation steps and array sizes are bounded too; those come back as error entries. The full list is in the [API reference](https://whit3rabbit.github.io/genui/api.html) and [Architecture](https://whit3rabbit.github.io/genui/architecture.html).

**Threads.** One instance per thread or worker. A `Library` or `Stream` cannot be shared with another worker; send JSON or text instead.

## 6. Streaming a model reply

A stream re-parses the whole buffer on each `render()`, so you can push every chunk but should render at most once per frame. The class below does that, and keeps the stream after the reply ends so clicks and typing can still change state.

```ts
import type { Json, Library, RenderResult, Stream } from "genui";

/** Calls `fn` once before the next paint, or after ~16 ms where there is no paint (Node). */
function nextFrame(fn: () => void): void {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => fn());
  else setTimeout(fn, 16);
}

/** One reply on screen: pushes chunks, draws at most once per frame, keeps the stream
 * for user input after the reply ends. Call free() when the reply leaves the screen. */
export class LiveReply {
  readonly #stream: Stream;
  readonly #draw: (r: RenderResult) => void;
  #done = false;
  #queued = false;
  #freed = false;

  constructor(lib: Library, draw: (r: RenderResult) => void) {
    this.#stream = lib.stream();
    this.#draw = draw;
  }

  push(chunk: string | Uint8Array): void {
    this.#stream.push(chunk);
    this.#schedule();
  }

  /** The reply ended: one final render, drawn now. */
  end(): RenderResult {
    this.#done = true;
    const r = this.#stream.finish();
    this.#draw(r);
    return r;
  }

  /** User input (`$name`): an Input's binding, or a @Set step. */
  set(name: string, value: Json): void {
    this.#stream.setState(name, value);
    this.#schedule();
  }

  free(): void {
    this.#freed = true;
    this.#stream.free();
  }

  #schedule(): void {
    if (this.#queued) return;
    this.#queued = true;
    nextFrame(() => {
      this.#queued = false;
      if (this.#freed) return;
      // After end(), finish() again: it re-renders the whole reply as final.
      this.#draw(this.#done ? this.#stream.finish() : this.#stream.render());
    });
  }
}
```

Feeding it from `fetch()`. Two body formats:

```ts
/** Reads a server-sent-events body whose `data:` lines are JSON `{ "text": "..." }`.
 * The payload shape is an example: use your provider's. */
export async function pumpSse(body: ReadableStream<Uint8Array>, reply: LiveReply): Promise<RenderResult> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffered = "";
  for (;;) {
    const { value, done } = await reader.read();
    buffered += decoder.decode(value, { stream: !done });
    const lines = buffered.split("\n");
    buffered = done ? "" : (lines.pop() ?? "");
    for (const line of lines) {
      if (!line.startsWith("data: ")) continue;
      const data = line.slice(6);
      if (data === "[DONE]") continue;
      const event = JSON.parse(data) as { text?: unknown };
      if (typeof event.text === "string") reply.push(event.text);
    }
    if (done) return reply.end();
  }
}

/** A plain-text body needs no decoding: push the bytes, a split character is fine. */
export async function pumpText(body: ReadableStream<Uint8Array>, reply: LiveReply): Promise<RenderResult> {
  const reader = body.getReader();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return reply.end();
    reply.push(value);
  }
}
```

Use:

```ts
const lib = genui.library(librarySpec);          // once per library, reuse across replies
const reply = new LiveReply(lib, (r) => setResult(r));
const res = await fetch("/api/chat", { method: "POST", body: JSON.stringify({ messages }) });
const final = await pumpSse(res.body!, reply);
// keep `reply` while the reply is on screen; reply.free() when it goes
```

Notes:
- The loops use `getReader()` rather than `for await` over the body, so they do not depend on async iteration of `ReadableStream`.
- If the model wraps the program in a Markdown code fence, genui strips the fence itself (`prepare` in `crates/genui-lang/src`).
- Show `final.errors` to the model, not the user, if you want it to repair the reply: the messages are written for it.

## 7. Drawing the tree (React)

The summary tree is `{ type, props }` nodes. Draw it with a recursive component that switches on `type`. The example covers part of the conformance fixture's library (`crates/genui-lang/tests/fixtures/1.0/library.json`: `Stack`, `Card`, `Text`, `Button`, `Input`, among others).

```tsx
import type { ReactNode } from "react";
import { isBinding, isComponent, type Json, type RenderResult } from "genui/types";

export interface ViewContext {
  state: RenderResult["state"];
  /** A click on a prop that holds an action. */
  act(action: Json | undefined): void;
  /** Typing into a bound prop: `binding` is "$name". */
  input(binding: string, value: string): void;
}

const text = (v: Json | undefined): string =>
  typeof v === "string" || typeof v === "number" ? String(v) : "";

function Children({ list, ctx }: { list: Json | undefined; ctx: ViewContext }): ReactNode {
  if (!Array.isArray(list)) return null;
  return list.map((child, i) => <GenuiNode key={i} node={child} ctx={ctx} />);
}

/** Draws one node of the summary tree. Text goes through React, never innerHTML. */
export function GenuiNode({ node, ctx }: { node: Json; ctx: ViewContext }): ReactNode {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (!isComponent(node)) return null;
  const p = node.props;
  switch (node.type) {
    case "Stack":
      return (
        <div style={{ display: "flex", flexDirection: p.direction === "row" ? "row" : "column", gap: 8 }}>
          <Children list={p.children} ctx={ctx} />
        </div>
      );
    case "Card":
      return (
        <section className="card">
          <h3>{text(p.title)}</h3>
          <Children list={p.children} ctx={ctx} />
        </section>
      );
    case "Text":
      return p.variant === "heading" ? <h4>{text(p.text)}</h4> : <p>{text(p.text)}</p>;
    case "Button":
      return (
        <button type="button" className={p.variant === "secondary" ? "secondary" : "primary"}
          onClick={() => ctx.act(p.action)}>
          {text(p.label)}
        </button>
      );
    case "Input": {
      const binding = isBinding(p.value) ? p.value.$binding : null;
      return (
        <input
          name={text(p.name)}
          placeholder={text(p.placeholder)}
          value={binding ? text(ctx.state[binding]) : text(p.value)}
          readOnly={binding === null}
          onChange={(e: { target: { value: string } }) => binding && ctx.input(binding, e.target.value)}
        />
      );
    }
    default:
      return null; // a type you do not draw (yet)
  }
}
```

Wiring it to a `LiveReply` (`result` is the last `RenderResult` you drew):

```tsx
const ctx: ViewContext = {
  state: result.state,
  act: (action) => runAction(action, reply, host),
  input: (binding, value) => reply.set(binding, value),
};
return <GenuiNode node={result.root} ctx={ctx} />;
```

Rules worth keeping:
- Props are untrusted model output. Render them as text. Never `dangerouslySetInnerHTML`, never a model string as `href`, `src` or `style` value without checking it.
- A prop that is `null` or absent is left out of `props`, so every prop read can be `undefined`.
- An unknown or misspelled `type` normally does not reach you (it is an `unknown-component` error and the node is dropped), but handle `default` anyway.
- Remember the stream is not React state. Keep the `LiveReply` in a ref, free it in the effect cleanup, and put each drawn `RenderResult` in state.

**The guards match by shape.** The summary format has no type tag. `isComponent` accepts any object with a string `type` and an object `props`; `isAction` any object with an `actions` array; `isBinding` any object with a string `$binding`. A plain data value the model wrote with those keys (an `{ type, props }` record inside a `Table` column's data, say) passes the guard too. Where it matters, decide by the library's schema for that prop, not by the guard. Also, `isAction` narrows to `{ actions: Json[] }`, not `ActionValue`, so check each step (next section).

## 8. Actions are data

genui never makes a call or opens a URL. A click handler reads the `{ actions: [{ action, args }] }` value and the host decides. Names come without `@`. The alternative is `Stream.dispatch(pointer, { form, label })`, which runs the steps in order against the stream's state and returns events and tool calls ([runtime reference](https://whit3rabbit.github.io/genui/api.html#61-the-runtime)); the rules below then apply to those events.

```ts
import { isAction, type ActionStep, type Json } from "genui";
import type { LiveReply } from "./live-reply.ts";

export interface ActionHost {
  /** Send text to the model as the user's next message. */
  sendToAssistant(text: string): void;
}

function isStep(v: Json): v is Json & ActionStep {
  return (
    typeof v === "object" && v !== null && !Array.isArray(v) &&
    typeof v.action === "string" && Array.isArray(v.args)
  );
}

/** Runs an action prop's steps. Call it only from a click handler. */
export function runAction(value: Json | undefined, reply: LiveReply, host: ActionHost): void {
  if (value === undefined || !isAction(value)) return;
  for (const step of value.actions) {
    if (!isStep(step)) continue;
    const [first, second] = step.args;
    switch (step.action) {
      case "ToAssistant":
        if (typeof first === "string") host.sendToAssistant(first);
        break;
      case "OpenUrl": {
        // Model-written URL: https only, opened after the user's click, without opener.
        if (typeof first !== "string" || !URL.canParse(first)) break;
        const url = new URL(first);
        if (url.protocol === "https:") window.open(url.href, "_blank", "noopener,noreferrer");
        break;
      }
      case "Set":
        // args: ["$name", value]
        if (typeof first === "string" && second !== undefined) reply.set(first, second);
        break;
      default:
        // Reset, Run, and custom actions (here: CopyToClipboard) are yours to define.
        break;
    }
  }
}
```

- `@Set($n, 5)` arrives as `{ action: "Set", args: ["$n", 5] }`: the state name as a string, then the evaluated value. `reply.set` calls `Stream.setState` and schedules a frame, so text that reads `$n` updates.
- `OpenUrl`: never open on render, only on a click, and only `https:`. Consider showing the host before leaving the app.
- `ToAssistant` text is model-written; treat it as a user message you are about to send on the user's behalf, and consider showing it.

## 9. Content Security Policy

Compiling WebAssembly in a page needs `'wasm-unsafe-eval'` in `script-src`:

```
Content-Security-Policy: script-src 'self' 'wasm-unsafe-eval'
```

That keeps JavaScript `eval` blocked. The policy applies to workers as well; check the CSP your worker script is served with.

If your policy cannot allow it:
- parse on the server (Node with this package, or Rust with `genui-lang`) and send `RenderResult` JSON to the page;
- in the page, import only `genui/types`. It has no wasm and no runtime besides the three guards;
- route user input (`setState`) and clicks back to the server, which owns the stream.

### Tauri

Parse in Rust with `genui-lang` (see [Rust](https://whit3rabbit.github.io/genui/rust.html) for commands and events) and emit the result. Type the payload with `genui/types`:

```ts
import { listen } from "@tauri-apps/api/event";
import type { RenderResult } from "genui/types";

export const unlisten = await listen<RenderResult>("genui-frame", (e) => draw(e.payload));
```

The event name is your app's. The shapes match only if Rust serializes the result the way `genui-ffi` does (`render_json` in `crates/genui-ffi/src/lib.rs`); `types.ts` describes that JSON.

## 10. Testing

In the binding:

```bash
cd bindings/typescript
npm test            # sh build-wasm.sh, then node --test test/*.test.ts
npm run typecheck   # tsc -p . (src/ only)
```

`test/genui.test.ts` covers: the ABI version and an import-free module, the conformance program cases (49 at the time of writing), the prompt byte for byte against lang-core's fixture, a stream split inside a UTF-8 character, user state across renders, actions as data, merge and validate, error codes and messages, freeing order, and 2,000 rounds of every call with flat memory. Pass a glob to `node --test`: Node 22 finds no `.ts` files in a bare directory. More in [Testing](https://whit3rabbit.github.io/genui/testing.html).

In your app:
- Load one instance per test file and reuse it; loading compiles about 1.6 MiB.
- Drive `Library.render(text, true)` with fixed replies and assert on `root`, `errors[].code` and `state`. Never assert on `message` or `hint` text.
- For streaming, push a reply in small byte slices (cut inside a multi-byte character) and assert that `finish()` equals `Library.render(text, true)`. Streaming equals parsing by design.
- To catch leaks, run your create/free path many times on a fresh instance and compare `memory.buffer.byteLength` before and after, as the binding's own test does.
- The vendored fixtures in `crates/genui-lang/tests/fixtures/1.0` are a ready source of inputs and expected output.

The examples in this document were type-checked with `tsc` 5.8 (`strict`, `noUnusedLocals`, `noUnusedParameters`) against `bindings/typescript/src`. The React example was checked against a minimal stand-in for React's types, not React itself. The streaming code (`LiveReply`, `pumpSse`, `pumpText`, and `runAction` for `Set` and `ToAssistant`) was run in Node 22.22 against a built `genui_ffi.wasm`.
