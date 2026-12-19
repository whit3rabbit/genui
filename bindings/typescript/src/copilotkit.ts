// genui as a CopilotKit frontend tool: the model calls `renderGenui({ program })`, the program
// renders while the arguments stream, and clicks come back through the host's functions.
//
// This file imports neither React nor CopilotKit, so the package keeps no dependencies.
// `GenuiReply` is a store for React's `useSyncExternalStore`; the component that draws it is
// the host's (docs/COPILOTKIT.md has a tested one).

import { ErrorCode, GenuiError } from "./index.ts";
import type { Library, Stream } from "./index.ts";
import type {
  Dispatch,
  HostEvent,
  Json,
  LangError,
  PromptOptions,
  QueryStatus,
  ToolCall,
} from "./types.ts";

/** The frontend tool's name. It takes one string argument, `program`. */
export const GENUI_TOOL_NAME = "renderGenui";

const PREAMBLE =
  `To show an interactive UI, call the ${GENUI_TOOL_NAME} tool with a complete openui-lang ` +
  "program as its `program` argument. openui-lang is a declarative UI language, described " +
  "below. The argument holds only code: no markdown fence, no explanation. Never write " +
  "openui-lang in a chat message.";

/** Enough for a model to repair a program without flooding its context. */
const MAX_REPORTED = 20;

/** The entry for `useAgentContext` that teaches the model the language and the library. It is
 * context, not the tool's description, because some providers cap a description's length. */
export function agentContext(
  lib: Library,
  options: PromptOptions = {},
): { description: string; value: string } {
  return {
    description: `How to write the program argument of the ${GENUI_TOOL_NAME} tool.`,
    value: lib.prompt({ preamble: PREAMBLE, ...options }),
  };
}

/** The tool handler's answer to the model: "UI generated", or what to repair. Pass the raw
 * argument; a call without a string `program` is reported too. */
export function checkProgram(lib: Library, program: unknown): string {
  if (typeof program !== "string") {
    return repair({ errors: [{ message: "`program` must be a string of openui-lang code" }] });
  }
  try {
    const r = lib.render(program);
    const errors = r.errors.filter((e) => e.severity !== "warning");
    if (errors.length === 0 && r.unresolved.length === 0 && !r.incomplete) return "UI generated";
    return repair({
      errors: errors.slice(0, MAX_REPORTED),
      moreErrors: Math.max(0, errors.length - MAX_REPORTED),
      undefinedNames: r.unresolved.slice(0, MAX_REPORTED),
      incomplete: r.incomplete,
    });
  } catch (e) {
    // A refused argument (a NUL in the text) is the model's to repair; a trap is not.
    if (!(e instanceof GenuiError) || e.code === ErrorCode.panic) throw e;
    return repair({ errors: [{ message: e.message }] });
  }
}

function repair(details: object): string {
  return JSON.stringify({
    status: "error",
    instruction:
      `The UI has errors. Call ${GENUI_TOOL_NAME} again with the whole corrected program. ` +
      "If a second attempt fails, answer in plain text instead.",
    ...details,
  });
}

/** A `continue_conversation` event as the text of a user message: the button's message, then
 * its context and the form's values. Visible on purpose: the user sees what is sent. */
export function promptText(event: HostEvent): string {
  const parts = [event.humanFriendlyMessage];
  const context = event.params.context;
  if (context !== undefined && context !== null) parts.push(`Context: ${JSON.stringify(context)}`);
  const values = Object.entries(event.formState).map(([name, v]) => [name, plain(name, v, 2)]);
  if (values.length > 0) parts.push(`Values: ${JSON.stringify(Object.fromEntries(values))}`);
  return parts.join("\n\n");
}

/** Form fields are `{ value, componentType }`, at page level or inside a form; the model needs
 * the value only. A `$variable` is the program's own data and is left as it is. */
function plain(name: string, v: Json, depth: number): Json {
  if (name.startsWith("$") || typeof v !== "object" || v === null || Array.isArray(v)) return v;
  if ("value" in v && "componentType" in v) return v.value;
  if (depth === 1) return v;
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, plain(k, x, depth - 1)]));
}

export type GenuiTool = (args: Json) => Json | Promise<Json>;

/** What the host does for a reply. A rejected promise shows up as `snapshot.error`. */
export interface GenuiHost {
  /** Send `text` as the user's next message. Called only for a click. */
  sendPrompt(text: string, event: HostEvent): unknown;
  /** Open an `https:` URL; any other scheme is refused before this. Called only for a click. */
  openLink(url: string): unknown;
  /** The library's custom actions. */
  onEvent?(event: HostEvent): unknown;
  /** Tools a `Query` may call. They run as soon as the program is complete, WITHOUT a click:
   * list only tools that read. */
  queries?: { [tool: string]: GenuiTool };
  /** Tools a `Mutation` may call. They run for a click. */
  mutations?: { [tool: string]: GenuiTool };
}

/** What to draw. A new object on every change, the same object in between. */
export interface GenuiSnapshot {
  /** The summary tree, or null before the first component. */
  root: Json;
  state: { [name: string]: Json };
  errors: LangError[];
  queries: { [statement: string]: QueryStatus };
  /** The program is complete: clicks and typing work. Draw controls disabled until then. */
  interactive: boolean;
  /** The last failure outside the program: the host refused or rejected a call, or genui
   * refused the text. Cleared by the next click. */
  error: string | null;
}

const MIN_FRAME_MS = 16;
/** A frame waits this many times the last render's duration, so a slow program leaves the
 * main thread at least four fifths of the time. */
const COST_FACTOR = 4;

/** One `renderGenui` call on screen. Call `free()` when it leaves the screen. */
export class GenuiReply {
  readonly #lib: Library;
  readonly #host: GenuiHost;
  readonly #listeners = new Set<() => void>();
  /** Set once the program is complete; holds state, forms and tool results. */
  #stream: Stream | null = null;
  #completed = false;
  #freed = false;
  #program: string | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #nextFrame = 0;
  #snapshot: GenuiSnapshot = {
    root: null,
    state: {},
    errors: [],
    queries: {},
    interactive: false,
    error: null,
  };

  constructor(lib: Library, host: GenuiHost) {
    this.#lib = lib;
    this.#host = host;
  }

  readonly getSnapshot = (): GenuiSnapshot => this.#snapshot;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  /** The tool call's `program` argument so far, whole, and whether the arguments are complete
   * (status `executing` or `complete`). Safe to call on every render with the same values. */
  update(program: unknown, complete: boolean): void {
    if (this.#freed || this.#completed) return;
    if (complete) {
      this.#complete(typeof program === "string" ? program : "");
      return;
    }
    // CopilotKit's partial parser gives `{}` for text it cannot read yet: keep the last frame.
    if (typeof program !== "string" || program === this.#program) return;
    this.#program = program;
    if (this.#timer !== null) return;
    const wait = this.#nextFrame - performance.now();
    if (wait <= 0) this.#frame();
    else this.#timer = setTimeout(() => this.#frame(), wait);
  }

  /** A click on the action value at `pointer` in `root`; see `Stream.dispatch`. */
  dispatch(pointer: string | null, options: { form?: string; label?: string } = {}): void {
    this.#act((s) => {
      this.#set({ error: null });
      this.#settle(s, s.dispatch(pointer, options));
    });
  }

  /** Typing into a bound prop: `name` with its `$`. */
  setState(name: string, value: Json): void {
    this.#act((s) => {
      s.setState(name, value);
      this.#redraw(s);
    });
  }

  /** Typing into an unbound field. The field shows its own text; genui keeps it for events. */
  setField(form: string | null, name: string, value: Json, componentType?: string): void {
    this.#act((s) => s.setField(form, name, value, componentType));
  }

  /** Refetch a query, for example on its `refresh` interval. */
  invalidate(statement: string): void {
    this.#act((s) => {
      s.invalidate(statement);
      this.#redraw(s);
    });
  }

  free(): void {
    this.#freed = true;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#listeners.clear();
    this.#stream?.free();
    this.#stream = null;
  }

  // While streaming, each frame renders the whole text instead of pushing the new part: the
  // partial parser can hand out a shorter string than before (a split escape) or half of a
  // surrogate pair, and a stream could not take either back. A stream re-parses its whole
  // buffer on each render anyway, so this costs the same.
  #frame(): void {
    this.#timer = null;
    const start = performance.now();
    try {
      const { root, state, errors } = this.#lib.render(this.#program ?? "", false);
      this.#set({ root, state, errors, error: null });
    } catch (e) {
      this.#fail(e);
    }
    const end = performance.now();
    this.#nextFrame = end + Math.max(MIN_FRAME_MS, COST_FACTOR * (end - start));
  }

  #complete(program: string): void {
    this.#completed = true;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    let stream: Stream | null = null;
    try {
      stream = this.#lib.stream();
      stream.push(program);
      this.#stream = stream;
      this.#redraw(stream, { interactive: true, error: null });
    } catch (e) {
      stream?.free();
      this.#stream = null;
      this.#set({ interactive: false });
      this.#fail(e);
    }
  }

  /** Runs `body` on the finished stream; before that, and after `free`, input is ignored. */
  #act(body: (stream: Stream) => void): void {
    if (this.#stream === null) return;
    try {
      body(this.#stream);
    } catch (e) {
      this.#fail(e);
    }
  }

  #redraw(stream: Stream, extra: Partial<GenuiSnapshot> = {}): void {
    const { root, state, errors } = stream.finish();
    const { calls, queries } = stream.toolCalls();
    this.#set({ root, state, errors, queries, ...extra });
    for (const call of calls) void this.#call(stream, call);
  }

  #settle(stream: Stream, d: Dispatch): void {
    // Not awaited one by one: `sendPrompt` may settle only when the agent's whole run ends,
    // and a link has to open inside the click or the browser blocks it.
    for (const event of d.events) void this.#event(event);
    for (const call of d.calls) void this.#call(stream, call);
    const refused = d.errors[0];
    if (refused) this.#set({ error: refused.message });
    if (stream === this.#stream) this.#redraw(stream);
  }

  async #call(stream: Stream, call: ToolCall): Promise<void> {
    const tools = (call.kind === "query" ? this.#host.queries : this.#host.mutations) ?? {};
    let answer: () => Dispatch;
    // hasOwn: the model picks the name, and `constructor` is not a tool.
    if (!Object.hasOwn(tools, call.tool)) {
      answer = () => stream.toolError(call.id, `tool-not-found: ${call.tool}`);
    } else {
      try {
        const result = (await tools[call.tool](call.args)) ?? null;
        // Checked here, so a result that is not JSON fails its own call.
        JSON.stringify(result);
        answer = () => stream.toolResult(call.id, result);
      } catch (e) {
        answer = () => stream.toolError(call.id, message(e));
      }
    }
    // The reply can leave the screen while the tool runs.
    this.#act((current) => {
      if (current === stream) this.#settle(stream, answer());
    });
  }

  async #event(event: HostEvent): Promise<void> {
    try {
      if (event.type === "continue_conversation") {
        await this.#host.sendPrompt(promptText(event), event);
      } else if (event.type === "open_url") {
        await this.#host.openLink(httpsUrl(event.params.url));
      } else if (this.#host.onEvent) {
        await this.#host.onEvent(event);
      } else {
        throw new Error(`no handler for the action ${event.type}`);
      }
    } catch (e) {
      this.#fail(e);
    }
  }

  #fail(e: unknown): void {
    this.#set({ error: message(e) });
  }

  #set(change: Partial<GenuiSnapshot>): void {
    if (this.#freed) return;
    this.#snapshot = { ...this.#snapshot, ...change };
    for (const listener of this.#listeners) listener();
  }
}

function httpsUrl(value: Json | undefined): string {
  const url = typeof value === "string" && URL.canParse(value) ? new URL(value) : null;
  if (url?.protocol !== "https:") throw new Error("link refused: only https links open");
  return url.href;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
