// The JSON shapes genui returns and accepts. The same shapes come back from the C ABI, the
// WebAssembly module (index.ts), and a Tauri command that serializes genui-lang's
// `Rendered` the way genui-ffi does, so a Tauri app can use these types without the wasm.

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** What the app knows and genui does not (`Stream.setEnv`). A built-in function that needs a
 * missing key gives null and a `runtime-error`. */
export interface Env {
  /** The current time, for `@Now` and `@Today`: `Date.now()`. */
  nowMs?: number;
  /** The user's zone as `[fromMs, minutesEastOfUtc]`, oldest first, at most 1000. */
  offsets?: [fromMs: number, minutes: number][];
  /** For `@Random`, `@Pick` and `@Shuffle`. Values change only when an action runs. */
  seed?: number;
}

/** A component in the summary tree. Props that are null or absent are left out. */
export interface ComponentNode {
  type: string;
  props: { [prop: string]: Json };
}

/** One step of an action. Names drop the `@`: ToAssistant, OpenUrl, Set, Reset, Run, or a
 * custom action's name. genui never runs a step: the host decides what it does. */
export interface ActionStep {
  action: string;
  args: Json[];
}

/** A prop that holds an action: `{ actions: [...] }`. */
export interface ActionValue {
  actions: ActionStep[];
}

/** A prop bound to state, such as an Input's value: `{ $binding: "$name" }`. */
export interface Binding {
  $binding: string;
}

/** An entry of `errors` (OpenUI Lang 1.1, section 8.3). `message` and `hint` are text for
 * the model; match on `code`. */
export interface LangError {
  /** `query` and `mutation` are failed tool calls. */
  source: "parser" | "runtime" | "query" | "mutation";
  code: string;
  statementId?: string;
  component?: string;
  path?: string;
  message: string;
  hint?: string;
  /** `warning` for an error the page still renders through. */
  severity?: "warning";
}

/** An entry of `diagnostics`: source text the parser dropped or cut without an error. */
export interface Diagnostic {
  code:
    | "statement-dropped"
    | "trailing-tokens"
    | "skipped-character"
    | "lost-arguments"
    | "unsupported-syntax"
    | "unknown-prop"
    | "limit-exceeded";
  /** `error`: the page may show a wrong value. `warning`: it is as written. */
  severity: "error" | "warning";
  statementId?: string;
  /** The source text concerned, at most 120 characters. */
  text: string;
  message: string;
  hint?: string;
}

/** One render of a reply. */
export interface RenderResult {
  /** The summary tree to draw, or null when nothing renders yet. */
  root: Json;
  errors: LangError[];
  /** Names referenced but never defined. */
  unresolved: string[];
  /** Statements the entry never reaches. */
  orphans: string[];
  /** The text ended inside an unclosed string or bracket. Usually while streaming, but a
   * final render that ends that way is incomplete too. */
  incomplete: boolean;
  /** State values after this render, `{ "$name": value }`. */
  state: { [name: string]: Json };
  /** Text the parser dropped or cut: `(1 + 2)^3` renders 3. Check for severity `error`
   * before trusting the page, or ask for a repair (`Library.repairPrompt`). */
  diagnostics: Diagnostic[];
}

/** `unchecked` means the pattern could mean something different from JavaScript's reading
 * of it. Never treat it as valid. */
export type ValidationResult =
  | { result: "valid" }
  | { result: "invalid"; rule: string }
  | { result: "unchecked"; rule: string };

export interface SignatureSpec {
  signature: string;
  description?: string;
}

export interface ComponentGroup {
  name: string;
  components?: string[];
  notes?: string[];
}

export type ToolSpec =
  | string
  | { name: string; description?: string; inputSchema?: Json; outputSchema?: Json };

/** OpenUI's library spec. `schema` is required: `schema.$defs` drives validation and
 * positional arguments. `components[*].signature` is needed only for the prompt.
 * Unknown keys are kept and ignored. */
export interface LibrarySpec {
  root?: string;
  components?: { [name: string]: SignatureSpec };
  componentGroups?: ComponentGroup[];
  functions?: { [name: string]: SignatureSpec };
  actions?: { [name: string]: SignatureSpec };
  schema: { $defs?: { [name: string]: Json }; [key: string]: Json | undefined };
  [key: string]: unknown;
}

/** Options for the system prompt: OpenUI lang-core's `PromptOptions`, plus `builtinActions`
 * and `fence`. */
export interface PromptOptions {
  tools?: ToolSpec[];
  toolCalls?: boolean;
  bindings?: boolean;
  builtinFunctions?: boolean;
  /** Built-in steps to document; prompt only. Default: all. */
  builtinActions?: Array<"Run" | "ToAssistant" | "OpenUrl" | "Set" | "Reset">;
  editMode?: boolean;
  inlineMode?: boolean;
  preamble?: string;
  examples?: string[];
  toolExamples?: string[];
  additionalRules?: string[];
  /** The info string of the code fence a program goes in, such as `ui`. Not in lang-core. */
  fence?: string;
}

// The runtime (genui.h "THE RUNTIME"). The module never makes a tool call or opens a URL:
// it says which calls are due and which events a click produced, and the host acts.

/** A tool call the host makes, then answers with `Stream.toolResult` / `toolError`. */
export interface ToolCall {
  id: number;
  kind: "query" | "mutation";
  /** The `Query` or `Mutation` statement. */
  statement: string;
  tool: string;
  args: Json;
  /** A query's refresh interval in seconds: call `Stream.invalidate` on that timer. */
  refresh?: number;
}

/** A host event (spec section 6.3). */
export interface HostEvent {
  /** `continue_conversation`, `open_url`, or a custom action's name. */
  type: string;
  humanFriendlyMessage: string;
  params: { [key: string]: Json };
  /** The nearest form around the component, when there is one. */
  formName?: string;
  formState: { [key: string]: Json };
}

/** What a click or a tool answer produced. */
export interface Dispatch {
  events: HostEvent[];
  /** Calls now due: a mutation the action waits on, queries whose arguments changed. */
  calls: ToolCall[];
  errors: LangError[];
}

export interface QueryStatus {
  loading: boolean;
  refetching: boolean;
  error: string | null;
}

export interface ToolCalls {
  calls: ToolCall[];
  queries: { [statement: string]: QueryStatus };
}

// Guards for walking `root`. The summary format has no type tag, so these go by shape: a
// plain data object with exactly these keys would match too. Check the library's schema
// for the prop when that matters.

export function isComponent(v: Json): v is { type: string; props: { [prop: string]: Json } } {
  return (
    typeof v === "object" &&
    v !== null &&
    !Array.isArray(v) &&
    typeof v.type === "string" &&
    typeof v.props === "object" &&
    v.props !== null &&
    !Array.isArray(v.props)
  );
}

export function isAction(v: Json): v is { actions: Json[] } {
  return typeof v === "object" && v !== null && !Array.isArray(v) && Array.isArray(v.actions);
}

export function isBinding(v: Json): v is { $binding: string } {
  return (
    typeof v === "object" && v !== null && !Array.isArray(v) && typeof v.$binding === "string"
  );
}
