// TypeScript binding over genui's WebAssembly module (genui-ffi built for wasm32).
//
// The module imports nothing: it cannot reach the network, files, timers or the page. It is
// the C ABI of crates/genui-ffi/include/genui.h plus `genui_alloc` / `genui_dealloc`, which
// this file uses to pass strings in and out of the module's memory.
//
// Works in Node and in browsers. A page with a Content-Security-Policy needs
// `'wasm-unsafe-eval'` in script-src to compile it. A host whose CSP cannot allow that
// calls genui-lang from Rust and uses only ./types.ts.

import type {
  Dispatch,
  Env,
  Json,
  LibrarySpec,
  PromptOptions,
  RenderResult,
  ToolCalls,
  ValidationResult,
} from "./types.ts";

export * from "./types.ts";

/** Must equal GENUI_ABI_VERSION in genui.h. */
export const ABI_VERSION = 2;

export const ErrorCode = {
  invalidArgument: 1,
  json: 2,
  library: 3,
  limit: 4,
  panic: 5,
} as const;

/** A non-zero return from the module. `code` is one of `ErrorCode`. */
export class GenuiError extends Error {
  readonly code: number;
  constructor(code: number, message: string) {
    super(message);
    this.name = "GenuiError";
    this.code = code;
  }
}

interface Exports {
  memory: WebAssembly.Memory;
  genui_abi_version(): number;
  genui_alloc(len: number): number;
  genui_dealloc(ptr: number, len: number): void;
  genui_last_error(buf: number, cap: number): number;
  genui_string_free(s: number): void;
  genui_library_new(spec: number, out: number): number;
  genui_library_free(lib: number): void;
  genui_prompt(lib: number, options: number, out: number): number;
  genui_render(lib: number, text: number, isFinal: number, out: number): number;
  genui_repair_prompt(lib: number, text: number, out: number): number;
  genui_stream_new(lib: number, out: number): number;
  genui_stream_free(s: number): void;
  genui_stream_push(s: number, bytes: number, len: number): number;
  genui_stream_render(s: number, out: number): number;
  genui_stream_finish(s: number, out: number): number;
  genui_stream_set_state(s: number, name: number, value: number): number;
  genui_stream_set_env(s: number, env: number): number;
  genui_stream_tool_calls(s: number, out: number): number;
  // uint64_t is a wasm i64: a BigInt in JavaScript.
  genui_stream_tool_result(s: number, id: bigint, result: number, error: number, out: number): number;
  genui_stream_dispatch(s: number, pointer: number, form: number, label: number, out: number): number;
  genui_stream_invalidate(s: number, statement: number): number;
  genui_stream_set_field(s: number, form: number, name: number, value: number, componentType: number): number;
  genui_merge(current: number, patch: number, out: number): number;
  genui_validate(value: number, rules: number, out: number): number;
}

const encoder = new TextEncoder();
// fatal: the module only returns UTF-8; anything else is a bug worth seeing.
const decoder = new TextDecoder("utf-8", { fatal: true });

/** The compiled module or its bytes (`genui_ffi.wasm`). */
/** This device's clock and time zone, with a new seed, for `Stream.setEnv`. The zone's changes
 * are looked up for a century each way, which takes some milliseconds: keep the result and
 * spread it with a new `nowMs` and `seed` for later streams. */
export function localEnv(now: Date = new Date()): Required<Env> {
  const week = 7 * 86_400_000;
  const east = (ms: number) => 0 - new Date(ms).getTimezoneOffset();
  const start = now.getTime() - 100 * 52 * week;
  const offsets: [number, number][] = [[start, east(start)]];
  for (let t = start; t < now.getTime() + 100 * 52 * week; t += week) {
    if (east(t) === east(t + week)) continue;
    // Zones change on a whole second.
    let [lo, hi] = [Math.floor(t / 1000), Math.floor((t + week) / 1000)];
    while (hi - lo > 1) {
      const mid = Math.floor((lo + hi) / 2);
      if (east(mid * 1000) === east(t)) lo = mid;
      else hi = mid;
    }
    offsets.push([hi * 1000, east(hi * 1000)]);
  }
  return { nowMs: now.getTime(), offsets, seed: Math.floor(Math.random() * 2 ** 53) };
}

export type WasmSource = WebAssembly.Module | BufferSource;

/** Instantiates the module. Each call gives an independent instance with its own memory. */
export async function loadGenui(source: WasmSource): Promise<Genui> {
  const module =
    source instanceof WebAssembly.Module ? source : await WebAssembly.compile(source);
  const instance = await WebAssembly.instantiate(module, {});
  return new Genui(instance.exports as unknown as Exports);
}

/** Calls into one module instance. Not thread-safe; each Worker loads its own. */
class Core {
  readonly x: Exports;
  // A trap (a Rust panic: wasm32 aborts instead of unwinding) can leave the module's memory
  // half-updated, so the instance is not used again after one.
  dead = false;

  constructor(x: Exports) {
    this.x = x;
  }

  bytes(): Uint8Array {
    // Re-read on every use: the buffer is replaced when memory grows.
    return new Uint8Array(this.x.memory.buffer);
  }

  run<T>(body: (temps: number[][]) => T): T {
    if (this.dead) {
      throw new GenuiError(ErrorCode.panic, "genui: the module trapped earlier; load a new one");
    }
    const temps: number[][] = [];
    try {
      return body(temps);
    } catch (e) {
      if (e instanceof WebAssembly.RuntimeError) {
        this.dead = true;
        throw new GenuiError(ErrorCode.panic, `genui: internal error (please report): ${e.message}`);
      }
      throw e;
    } finally {
      if (!this.dead) {
        for (const [ptr, len] of temps) this.x.genui_dealloc(ptr, len);
      }
    }
  }

  alloc(temps: number[][], len: number): number {
    // usize comes back as a signed i32: >>> 0 keeps pointers past 2 GiB positive.
    const ptr = this.x.genui_alloc(len) >>> 0;
    if (ptr === 0) throw new GenuiError(ErrorCode.limit, "genui: out of memory");
    temps.push([ptr, len]);
    return ptr;
  }

  /** A NUL-terminated copy of `s`. A NUL inside it would cut the string short in C, so it
   * is refused instead. */
  cstr(temps: number[][], s: string, name: string): number {
    if (s.includes("\0")) {
      throw new GenuiError(ErrorCode.invalidArgument, `${name} must not contain a NUL character`);
    }
    const b = encoder.encode(s);
    const ptr = this.alloc(temps, b.length + 1);
    const mem = this.bytes();
    mem.set(b, ptr);
    mem[ptr + b.length] = 0;
    return ptr;
  }

  buffer(temps: number[][], b: Uint8Array): number {
    const ptr = this.alloc(temps, b.length);
    this.bytes().set(b, ptr);
    return ptr;
  }

  /** A pointer-sized slot for an out parameter, zeroed. */
  slot(temps: number[][]): number {
    const ptr = this.alloc(temps, 4);
    new DataView(this.x.memory.buffer).setUint32(ptr, 0, true);
    return ptr;
  }

  readSlot(slot: number): number {
    return new DataView(this.x.memory.buffer).getUint32(slot, true);
  }

  check(rc: number): void {
    if (rc === 0) return;
    const len = this.x.genui_last_error(0, 0) >>> 0;
    let message = `genui error ${rc}`;
    if (len > 0) {
      const buf = this.x.genui_alloc(len + 1) >>> 0;
      if (buf !== 0) {
        this.x.genui_last_error(buf, len + 1);
        message = decoder.decode(this.bytes().slice(buf, buf + len));
        this.x.genui_dealloc(buf, len + 1);
      }
    }
    throw new GenuiError(rc, message);
  }

  /** Reads a string the module returned through `slot`, then frees it. */
  takeString(slot: number): string {
    const ptr = this.readSlot(slot);
    const mem = this.bytes();
    let end = ptr;
    while (mem[end] !== 0) end++;
    const s = decoder.decode(mem.slice(ptr, end));
    this.x.genui_string_free(ptr);
    return s;
  }
}

/** One loaded module: libraries, streams, merge and validation. */
export class Genui {
  readonly #core: Core;

  constructor(exports: Exports) {
    this.#core = new Core(exports);
    const v = exports.genui_abi_version();
    if (v !== ABI_VERSION) {
      throw new GenuiError(
        ErrorCode.invalidArgument,
        `genui: module ABI ${v}, this binding expects ${ABI_VERSION}`,
      );
    }
  }

  abiVersion(): number {
    return this.#core.x.genui_abi_version();
  }

  /** A library from OpenUI's library spec (object or JSON text). Free it when done. */
  library(spec: LibrarySpec | string): Library {
    const json = typeof spec === "string" ? spec : JSON.stringify(spec);
    const core = this.#core;
    const handle = core.run((t) => {
      const out = core.slot(t);
      core.check(core.x.genui_library_new(core.cstr(t, json, "spec"), out));
      return core.readSlot(out);
    });
    return new Library(core, handle);
  }

  /** Edit mode: applies a patch program to the current one and returns the merged text. */
  merge(current: string, patch: string): string {
    const core = this.#core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(
        core.x.genui_merge(core.cstr(t, current, "current"), core.cstr(t, patch, "patch"), out),
      );
      return core.takeString(out);
    });
  }

  /** Checks a field value against validation rules such as `{ required: true }`. */
  validate(value: Json, rules: { [rule: string]: Json }): ValidationResult {
    const core = this.#core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(
        core.x.genui_validate(
          core.cstr(t, JSON.stringify(value), "value"),
          core.cstr(t, JSON.stringify(rules), "rules"),
          out,
        ),
      );
      return JSON.parse(core.takeString(out)) as ValidationResult;
    });
  }
}

/** Base for objects that own a handle in the module. */
abstract class Handle {
  protected readonly core: Core;
  #handle: number;

  constructor(core: Core, handle: number) {
    this.core = core;
    this.#handle = handle;
  }

  protected get handle(): number {
    if (this.#handle === 0) {
      throw new GenuiError(ErrorCode.invalidArgument, `genui: ${this.constructor.name} was freed`);
    }
    return this.#handle;
  }

  protected abstract release(handle: number): void;

  /** Frees the handle. Safe to call twice. */
  free(): void {
    if (this.#handle !== 0 && !this.core.dead) this.release(this.#handle);
    this.#handle = 0;
  }

  [Symbol.dispose](): void {
    this.free();
  }
}

export class Library extends Handle {
  protected release(h: number): void {
    this.core.x.genui_library_free(h);
  }

  /** The system prompt for this library, byte-identical to OpenUI lang-core's without `fence` or `builtinActions`. */
  prompt(options?: PromptOptions): string {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      const opts = options === undefined ? 0 : core.cstr(t, JSON.stringify(options), "options");
      core.check(core.x.genui_prompt(this.handle, opts, out));
      return core.takeString(out);
    });
  }

  /** The next user message for a model whose finished reply has problems, or null when there
   * is nothing to repair. Apply the answer with `genui.merge`; when the message asks for the
   * whole program, the answer replaces `text`. */
  repairPrompt(text: string): string | null {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(core.x.genui_repair_prompt(this.handle, core.cstr(t, text, "text"), out));
      return core.takeString(out) || null;
    });
  }

  /** Renders a whole reply. `isFinal` false: the reply is still streaming, so an
   * unfinished last statement is not an error. */
  render(text: string, isFinal = true): RenderResult {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(core.x.genui_render(this.handle, core.cstr(t, text, "text"), isFinal ? 1 : 0, out));
      return JSON.parse(core.takeString(out)) as RenderResult;
    });
  }

  /** A stream for one reply. It keeps the library alive, so freeing the library first is
   * safe. Free the stream when done. */
  stream(): Stream {
    const core = this.core;
    const handle = core.run((t) => {
      const out = core.slot(t);
      core.check(core.x.genui_stream_new(this.handle, out));
      return core.readSlot(out);
    });
    return new Stream(core, handle);
  }
}

export class Stream extends Handle {
  protected release(h: number): void {
    this.core.x.genui_stream_free(h);
  }

  /** Appends text or raw UTF-8 bytes (a multi-byte character may be split across pushes). */
  push(chunk: string | Uint8Array): void {
    const bytes = typeof chunk === "string" ? encoder.encode(chunk) : chunk;
    if (bytes.length === 0) return;
    const core = this.core;
    core.run((t) => {
      core.check(core.x.genui_stream_push(this.handle, core.buffer(t, bytes), bytes.length));
    });
  }

  /** Renders what has been pushed so far. */
  render(): RenderResult {
    return this.#emit((h, out) => this.core.x.genui_stream_render(h, out));
  }

  /** Ends the reply and renders it final. A push after this starts a new reply. */
  finish(): RenderResult {
    return this.#emit((h, out) => this.core.x.genui_stream_finish(h, out));
  }

  /** User input: `name` with its `$` ("$sel"). Later defaults never overwrite it. */
  setState(name: string, value: Json): void {
    const core = this.core;
    core.run((t) => {
      core.check(
        core.x.genui_stream_set_state(
          this.handle,
          core.cstr(t, name, "name"),
          core.cstr(t, JSON.stringify(value), "value"),
        ),
      );
    });
  }

  /** The clock, time zone and random seed the built-in functions (`@Today`, `@FormatDate`,
   * `@Random`, ...) need; `localEnv()` makes one. Replaces the last one; the next render uses
   * it. */
  setEnv(env: Env): void {
    const core = this.core;
    core.run((t) => {
      core.check(
        core.x.genui_stream_set_env(this.handle, core.cstr(t, JSON.stringify(env), "env")),
      );
    });
  }

  /** After `finish`: the queries due now, each returned once, and every query's fetch
   * state. Make each call, then answer it with `toolResult` or `toolError`. */
  toolCalls(): ToolCalls {
    return this.#json((h, out) => this.core.x.genui_stream_tool_calls(h, out));
  }

  /** The result of tool call `id`. A query result replaces its defaults in later renders; a
   * mutation's resumes the action that ran it. Returns that action's events and the calls
   * now due. */
  toolResult(id: number, result: Json): Dispatch {
    return this.#answer(id, JSON.stringify(result), null);
  }

  /** Tool call `id` failed. A message starting `tool-not-found:` reports that code (the host
   * has no such tool). A failed mutation stops the action that ran it. */
  toolError(id: number, message: string): Dispatch {
    return this.#answer(id, null, message);
  }

  /** A click. `pointer` is the JSON pointer of an action value in the last render's `root`
   * (`/props/children/0/props/action`), or null for a component with no action, which sends
   * `continue_conversation` with `label`. `form` is the nearest form's name. */
  dispatch(pointer: string | null, options: { form?: string; label?: string } = {}): Dispatch {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      const opt = (s: string | undefined, name: string) =>
        s === undefined ? 0 : core.cstr(t, s, name);
      core.check(
        core.x.genui_stream_dispatch(
          this.handle,
          pointer === null ? 0 : core.cstr(t, pointer, "pointer"),
          opt(options.form, "form"),
          opt(options.label, "label"),
          out,
        ),
      );
      return JSON.parse(core.takeString(out)) as Dispatch;
    });
  }

  /** Fetch query `statement` again on the next `toolCalls` (a refresh timer, a retry). */
  invalidate(statement: string): void {
    const core = this.core;
    core.run((t) => {
      core.check(core.x.genui_stream_invalidate(this.handle, core.cstr(t, statement, "statement")));
    });
  }

  /** A form field the user changed: `form` is the nearest form's name, or null for a
   * page-level field. It reaches the host in each event's `formState`. */
  setField(form: string | null, name: string, value: Json, componentType?: string): void {
    const core = this.core;
    core.run((t) => {
      core.check(
        core.x.genui_stream_set_field(
          this.handle,
          form === null ? 0 : core.cstr(t, form, "form"),
          core.cstr(t, name, "name"),
          core.cstr(t, JSON.stringify(value), "value"),
          componentType === undefined ? 0 : core.cstr(t, componentType, "componentType"),
        ),
      );
    });
  }

  #answer(id: number, result: string | null, error: string | null): Dispatch {
    if (!Number.isSafeInteger(id) || id < 0) {
      throw new GenuiError(ErrorCode.invalidArgument, "id must be a tool call's id");
    }
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(
        core.x.genui_stream_tool_result(
          this.handle,
          BigInt(id),
          result === null ? 0 : core.cstr(t, result, "result"),
          error === null ? 0 : core.cstr(t, error, "error"),
          out,
        ),
      );
      return JSON.parse(core.takeString(out)) as Dispatch;
    });
  }

  #json<T>(call: (h: number, out: number) => number): T {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(call(this.handle, out));
      return JSON.parse(core.takeString(out)) as T;
    });
  }

  #emit(call: (h: number, out: number) => number): RenderResult {
    const core = this.core;
    return core.run((t) => {
      const out = core.slot(t);
      core.check(call(this.handle, out));
      return JSON.parse(core.takeString(out)) as RenderResult;
    });
  }
}
