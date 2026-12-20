# genui API reference

A render takes a library spec and a model reply. It returns a tree of components, state and diagnostics. This reference covers the JSON formats, error codes, validation rules, prompt options and C ABI.

See the [architecture guide](https://whit3rabbit.github.io/genui/architecture.html) for the pipeline or the [integration guide](https://whit3rabbit.github.io/genui/integrating.html) for working examples.

## JSON schemas

Use these draft 2020-12 schemas to check the JSON crossing the C ABI.

| File | Describes |
| --- | --- |
| [schema/render-result.schema.json](https://whit3rabbit.github.io/genui/schema/render-result.schema.json) | A render result, summary nodes, `LangError` |
| [schema/validation-result.schema.json](https://whit3rabbit.github.io/genui/schema/validation-result.schema.json) | The result of `genui_validate` |
| [schema/prompt-options.schema.json](https://whit3rabbit.github.io/genui/schema/prompt-options.schema.json) | The options of `genui_prompt` |
| [schema/tool-calls.schema.json](https://whit3rabbit.github.io/genui/schema/tool-calls.schema.json) | The result of `genui_stream_tool_calls`, `ToolCall` |
| [schema/dispatch.schema.json](https://whit3rabbit.github.io/genui/schema/dispatch.schema.json) | The result of `genui_stream_dispatch` and `genui_stream_tool_result`, host events |

ABI version 2. Sources of truth: `crates/genui-lang/src/{library,document,error,eval,rules,prompt}.rs` and `crates/genui-ffi/src/lib.rs`.

## 1. The library spec

OpenUI's LibrarySpec (`spec/prompt.md`, section 2). The fixture library is a complete example: `crates/genui-lang/tests/fixtures/1.0/library.json`.

```json
{
  "root": "Stack",
  "components": { "Text": { "signature": "Text(text: string, variant?: \"body\" | \"heading\")", "description": "A run of text" } },
  "functions": { "Upper": { "signature": "Upper(text: string) → string" } },
  "actions": { "CopyToClipboard": { "signature": "CopyToClipboard(text: string)" } },
  "schema": {
    "properties": { "Text": { "$ref": "#/$defs/Text" } },
    "$defs": {
      "Text": { "properties": { "text": { "type": "string" }, "variant": { "type": "string", "enum": ["body", "heading"] } }, "required": ["text"] }
    },
    "functions": { "Upper": { "params": { "properties": { "text": { "type": "string" } }, "required": ["text"] }, "returns": { "type": "string" } } },
    "actions": { "CopyToClipboard": { "params": { "properties": { "text": { "type": "string" } }, "required": ["text"] } } }
  }
}
```

### Keys

Read by `Library::from_value` (`library.rs`) for validation and evaluation, and by `PromptSpec` (`prompt.rs`) for the prompt. Unknown keys are ignored by both.

| Key | Required | Used by | Meaning |
| --- | --- | --- | --- |
| `schema` | Yes | Library | The only required key. Any JSON value; a non-object gives an empty library |
| `schema.$defs` | No | Library | Component schemas, and anything they `$ref` |
| `schema.properties` | No | Library | Its keys are the component names, in this order. A key with no `$defs` entry is skipped. **Absent: every `$defs` key is a component**, helper definitions included (see below) |
| `schema.functions.<name>` | No | Library | A custom function: `params` (an object schema, read for `properties` and `required`) and `returns` (a schema the host's result is checked against) |
| `schema.actions.<name>` | No | Library | A custom action: `params` as above |
| `root` | No | Both | The root component. Without it there is no fallback entry (section 2.4). The prompt says `Root` when it is absent |
| `components.<name>.signature` | Prompt only | Both | Printed in the prompt. Also the only place bindable props are declared: a prop printed `name: $binding<...>` or `name?: $binding<...>` takes a two-way binding |
| `components.<name>.description` | No | Both | Falls back to the `$defs` entry's `description` |
| `functions`, `actions` (top level) | No | Both | `signature` and `description` for the prompt. Their params come from `schema.functions` and `schema.actions`, never from here |
| `componentGroups` | No | Prompt | `[{name, components?, notes?}]`, groups the component list |
| `format` | No | Both | How pages are written: `"openui"` (default) or `"jsx"` ([JSX pages](https://whit3rabbit.github.io/genui/jsx.html)). Read from the spec only, not from prompt options. Any other value fails both |
| `id`, `version` | No | Library | Read, not used |

`genui_library_new` accepts a spec with no `components`. `genui_prompt` on that spec works, but if `components` is present every entry needs `signature`, or the prompt fails with `library spec: missing field \`signature\`` (`GENUI_ERR_JSON`).

### Positional arguments

A call maps arguments to props by position, in the key order of the component's `properties` (functions and actions: of `params.properties`). `serde_json` is built with `preserve_order` for this. Re-encoding a spec through a JSON library that sorts keys changes the meaning of every call.

For each param (`Evaluator::component` and `bind_params` in `eval.rs`):

1. A `$variable` argument to a bindable prop becomes a binding (`{"$binding": "$name"}`). To any other prop it reads the state value.
2. Otherwise the argument is evaluated. Null, absent, or a value that does not fit the slot all count as missing. A computed value that does not fit also adds a runtime `type-mismatch` on a final render.
3. A missing param takes its schema's `default`. Still missing and in `required`: a component is dropped (left out of arrays; the parent drops too if that slot was required), a function call reads null, a custom action does nothing.

What a slot accepts (`Library::slot`, `Evaluator::check`):

| Schema | Accepts |
| --- | --- |
| `{"$ref": "#/$defs/<Component>"}`, or `anyOf`/`oneOf` of component refs only | Any component |
| `{"$ref": "#/$defs/ActionExpression"}`, a ref to a library or built-in action, or `anyOf` holding one | Anything |
| `{}` or not an object | Anything |
| A `$binding` (a `$name` in a bindable prop) | Any slot: the schema describes the bound value, which the host checks |
| `type`: `string` | Strings |
| `type`: `number` or `integer` | Any number (`integer` does not reject 1.5) |
| `type`: `boolean`, `object`, `null` | That type |
| `type`: `array` | Arrays; each non-null item is checked against `items` and dropped if it does not fit |
| `enum` | Checked only on a final render |
| `anyOf`, `oneOf` | The first option that fits |

Other JSON Schema keywords (`minLength`, `pattern`, `format`, ...) are ignored. `$ref` resolves only `#/$defs/<name>`, up to 8 levels.

### What makes `Library::from_json` fail

`LibraryError(String)`, and `GENUI_ERR_LIBRARY` over the C ABI, except where noted. Messages verified against the WebAssembly build.

| Input | Message |
| --- | --- |
| Not JSON | serde's text, such as `EOF while parsing an object at line 1 column 1` (`GENUI_ERR_JSON` over the C ABI, prefixed `spec_json: `) |
| JSON `null` | C ABI only: `spec_json must not be null` (`GENUI_ERR_INVALID_ARGUMENT`) |
| No `schema` key, or not an object (`[]`) | ``missing `schema` `` |
| A component, function or action named like a built-in (`Count`, `First`, `Last`, `Sum`, `Avg`, `Min`, `Max`, `Filter`, `Sort`, `Round`, `Abs`, `Floor`, `Ceil`, `Each`, `Set`, `Reset`, `Run`, `ToAssistant`, `OpenUrl`) or `Query`, `Mutation`, `Action`, `true`, `false`, `null` | `` `<name>` is a reserved name `` |
| A function or an action with a component's name | `` `<name>` is both a component and a function `` (also for an action) |

Not rejected: a function and an action with the same name, an empty library, unknown keys. Because a spec without `schema.properties` makes every `$defs` entry a component, the fixture library without `properties` fails (``"`OpenUrl` is a reserved name"``), and a library whose `ActionExpression` lands among the components turns every action prop into a component slot, so actions are refused as `type-mismatch`.

### Functions and actions

A function in `schema.functions` is called through the Rust `Host` trait (`eval.rs`). `StdHost` implements the functions below. The C ABI and every binding always use it. Any other function reads null over the C ABI, and a final render reports `runtime-error` `@<name> failed: no implementation for @<name>`; a Rust host can implement its own. A result that does not fit `returns` is null plus a `runtime-error`. A custom action is never run: it comes back as a step (section 2.2).

### Built-in library functions

genui implements the 59 functions of OpenUI's Intelligent UI library ([libraries/intelligent-ui.json](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json)). They run only when the library declares them, with the same parameter names as that spec: copy the entries you want into your own. Text is US English.

| Group | Functions |
| --- | --- |
| Lists | `Append` `Prepend` `Concat` `Remove` `RemoveAt` `Update` `Toggle` `Includes` `Find` `IndexOf` `Take` `Slice` `Unique` `Reverse` `Range` `Pick` `Shuffle` `Flatten` `Chunk` |
| Numbers | `Pow` `Sqrt` `Random` `Clamp` `Percent` `Lerp` `Allocate` `Payment` `Convert` |
| Text | `Format` `Join` `Plural` `Pad` `Upper` `Lower` `Trim` `Capitalize` `Split` `Replace` `Duration` `Default` `MixColor` |
| Dates | `Now` `Today` `FormatDate` `AddDays` `AddMonths` `DaysBetween` `MonthsBetween` `StartOf` |
| Rows for charts | `GroupBy` `Pivot` `Top` `Between` `Bucket` `Cumulative` `MovingAvg` `Change` `Histogram` `Stats` |

genui has no clock, time zone or randomness. The host passes them with `genui_stream_set_env`:

```json
{ "nowMs": 1791581400000, "offsets": [[1772953200000, -240], [1793512800000, -300]], "seed": 42 }
```

| Key | Needed by | Meaning |
| --- | --- | --- |
| `nowMs` | `Now`, `Today` | The current time in milliseconds since 1970 UTC. It stands still until you set it again |
| `offsets` | `Today`, and any date given as a timestamp or a date-time | The user's zone: `[fromMs, minutes]` pairs, oldest first, at most 1000. Each offset, in minutes east of UTC, holds from `fromMs` until the next; the first also holds before it. A plain `YYYY-MM-DD` needs no zone |
| `seed` | `Random`, `Pick`, `Shuffle` | Any number. Values stay the same from one render to the next and change when an action runs |

A function that needs a missing key gives null and a `runtime-error`: a guess would show the wrong day without a sign of it. `genui_render` has no environment, so use a stream for a page with dates. Swift's `setEnv(now:timeZone:seed:)` and TypeScript's `localEnv()` read the device's zone. Elsewhere, ask the platform for its UTC offset at weekly steps and search each change to the second.

Differences from the TypeScript originals: an argument of the wrong type is refused, not converted; date text is read only when its meaning is clear (`"5"` and `"garbage 2026"` are dates to some JavaScript engines); Saudi riyals print as `SAR`.

## 2. The render result

`genui_render`, `genui_stream_render` and `genui_stream_finish` return:

```json
{
  "root": { "type": "Stack", "props": { "children": [] } },
  "errors": [],
  "unresolved": [],
  "orphans": [],
  "incomplete": false,
  "state": { "$name": "x" },
  "diagnostics": []
}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `root` | summary node or `null` | The entry, summarized. Null when there is no entry yet, the entry is not a component, or a fatal error (`parse-failed`, `limit-exceeded`) stopped the render |
| `errors` | `LangError[]` | Section 3. Order: parser errors of each statement in program order, a fatal error or `no-root`, then runtime errors |
| `unresolved` | `string[]` | Names referenced and never defined, plus a statement that closes a reference cycle (fixture `evaluation/003-ref-cycle` lists `a`). Sorted, unique |
| `orphans` | `string[]` | Value statements not reached from the entry, queries, mutations or state declarations. Empty when there is no entry |
| `incomplete` | `boolean` | The text ended inside an unclosed string or bracket. Also true on a final render that ends that way (fixture `streaming/006-truncated-string-escape`) |
| `state` | object | Added by `genui-ffi` (`render_json`); genui-lang's `Rendered` has no `state`. Every `$name` the program declares or references, plus names the host set. Plain JSON: a component or action reads `null`, a binding reads its `$name` string |
| `diagnostics` | `Diagnostic[]` | Source text the parser dropped or cut. See below |

### Diagnostics

OpenUI's grammar is lenient. A line that does not parse, text after a complete expression and an unknown character are ignored without an error, so `(1 + 2)^3` renders 3. The conformance fixtures fix the content of `errors`, so genui reports these cases in a list of its own. The render itself does not change.

| `code` | Example | What happened |
| --- | --- | --- |
| `statement-dropped` | `r = 2 ** 3` | The statement does not parse and is missing |
| `trailing-tokens` | `r = (1 + 2)^3` | The value stops early. `text` is the ignored part |
| `skipped-character` | `r = 2 ^ -3` | Reads as `2 - 3`. Not reported for `;` or white space |
| `lost-arguments` | `r = total(2.5)`, `xs.map(...)` | Not a function call: only `@Name(...)` is |
| `unsupported-syntax` | `<text>{fetch(x)}</text>` | [JSX pages](https://whit3rabbit.github.io/genui/jsx.html) only: the element or statement is missing |
| `unknown-prop` | `<text className="x">` | JSX pages only: the prop is ignored |
| `limit-exceeded` | | Last entry, counting the problems past the limit of 50 |

Fields: `code`, `severity`, `statementId?`, `text` (at most 120 characters), `message`, `hint?`. `severity` is `error` when the page may show a wrong or missing value, and `warning` when it is as written (a trailing comma). Entries of a statement that is still streaming are held back, as parser errors are.

A host that draws numbers a user will rely on should refuse a page with an `error` entry, or ask the model to repair it: `genui_repair_prompt` writes the request, and `genui_merge` applies the answer. Pass it the whole answer: the request does not ask for a code fence, so do not look for one. Ask once or twice, not in a loop.

Entry rule (`Document::render`): the statement named `root`, else the first value statement whose expression is a call to the library's `root` component.

### Summary nodes (Appendix B)

There is no type tag. A host tells nodes apart by shape and, where data could look the same, by the library's schema for the prop.

| Node | Shape | Rules |
| --- | --- | --- |
| Component | `{"type": "Name", "props": {...}}` | Props in schema order. A null or absent prop is left out |
| Action value | `{"actions": [step, ...]}` | `Action([...])` or a lone action call. A plain list of action calls is a list of action values, one step each (fixture `actions/011`) |
| Step | `{"action": "Name", "args": [...]}` | Below |
| Binding | `{"$binding": "$name"}` | Only in a bindable prop |
| Array | `[...]` | Items kept as they are, nulls included. An unresolved reference or dropped component is left out |
| Object | `{...}` | Program key order. Null values kept |
| Number | JSON number | Integral values below 2^53 are integers (`10`, not `10.0`). A binary operator that gives NaN gives 0; any other NaN or infinity is written `null` |

Steps (`summarize_step` in `eval.rs`; fixtures README):

| Call | `action` | `args` | Dropped (no step, no error) when |
| --- | --- | --- | --- |
| `@ToAssistant(message, context?)` | `ToAssistant` | `[message]`, or `[message, context]` when the context is not null | No argument |
| `@OpenUrl(url)` | `OpenUrl` | `[url]` | No argument |
| `@Set($v, value)` | `Set` | `["$v", value]`, the value evaluated with the state of this render | The first argument is not a `$variable` |
| `@Reset($a, $b)` | `Reset` | `["$a", "$b"]`, `$variable` arguments only | No `$variable` argument |
| `@Run(name)` | `Run` | `["name"]` | The argument is not a bare name |
| `@Custom(a, b)` | `Custom` (the library name) | Values in `params` key order; a missing optional one is its `default` or `null` | A required argument is missing or null, or any argument has the wrong type: the action value is `{"actions": []}` |

A `@Set` whose value contains that same `@Set` (a button whose value reads `root`) shows `null` in the inner copy instead of recursing. Actions in a state default read as null.

## 3. Errors

`LangError`, section 8.3 of the spec (`error.rs`):

| Field | Present | Meaning |
| --- | --- | --- |
| `source` | Always | `parser` or `runtime`; `query` or `mutation` for a failed tool call (section 6.1) |
| `code` | Always | Below. Match on this |
| `statementId` | Usually | The statement being checked or evaluated. Absent on `parse-failed`, `limit-exceeded` and `no-root` |
| `component` | Parser argument errors | The component, function or action called |
| `path` | Argument errors | JSON Pointer into the arguments: `/text`, `/children/2` |
| `message` | Always | Written for the model. Never show it to the user |
| `hint` | Some | For the model: `Signature: Text(text*, variant). * marks required` or `Available: ...` |
| `severity` | `no-root` fallback only | `"warning"`: the page renders through it |

Every code a render emits. Failed tool calls add `tool-not-found`, `mcp-error` and `tool-error` (section 6.1):

| Code | Source | When |
| --- | --- | --- |
| `parse-failed` | parser | Final render, the text is not empty after fences and comments are removed, and no statement parsed. Fatal: `root` null, lists empty |
| `limit-exceeded` | parser | The text is over 512 KiB (524,288 bytes), or holds more than 4,096 statements. Fatal, final or not |
| `no-root` | parser | Final render with no entry (no `root` statement and no call to the root component), or the fallback entry renders nothing. Empty text and a reply of only comments give this, not `parse-failed` |
| `no-root` | parser, `severity: "warning"` | Final render, no `root` statement, and the first call to the root component rendered. `root` is set |
| `no-root` | runtime | Final render, `root` exists but is not a component (`root = 5`) |
| `unknown-component` | parser | A call to a component the library lacks. The call is dropped |
| `unknown-function` | parser | `@Name` is not a built-in, a library function or a library action. Reads null |
| `inline-reserved` | parser | `Query` or `Mutation` anywhere but the whole right side of a statement |
| `excess-args` | parser | More arguments than params. For functions and actions only on a final render |
| `missing-required` | parser | A required param with no `default` has no argument |
| `null-required` | parser | A required param with no `default` gets a literal `null` |
| `type-mismatch` | parser, runtime | `parser`: a literal argument (or array item, with its own `path`) does not fit the slot. Enums and function arguments only on a final render. `runtime`, final render only: a computed component argument (a reference, an expression, a `$state` read) does not fit its prop, so the prop fell back to its default or the component was dropped |
| `query-cycle` | runtime | Final render only: queries that read their own result through each other. They are never requested |
| `runtime-error` | runtime | The 200,000-step budget or the 128-level evaluation depth was passed (reported once, final or not, and evaluation stops); the `$state` defaults together passed the budget (`statementId` is the default where they stopped; later defaults are null), or one default was cut by the depth, array or string limit (`statementId` names it); an array passed 10,000 items or a string passed 1 MiB (reported once per kind, and evaluation goes on); on a final render also: a custom function failed or has no host, returned a value that does not fit `returns`, or got a non-literal argument of the wrong type |

While streaming (`is_final` false) the last statement is still being written: its parser errors are left out until it completes, and `parse-failed`, `no-root` and most `runtime-error`s wait for the final render.

Limits that cut or drop and still render the rest:
- An expression nested deeper than 96 levels (`parser::MAX_DEPTH`), or with more than 512 operators in one chain (`parser::MAX_HEIGHT`: `a+1+1...`), drops its statement, with a parser `limit-exceeded` entry whose `statementId` names it (held back while that statement is still streaming) (`tests/limits.rs`, `deep_nesting_drops_the_statement`). References to it then show in `unresolved`.
- An array past 10,000 items (`eval::MAX_ARRAY`: literals, `@Each`) is cut to 10,000, with a `runtime-error`.
- A string `+` whose result would pass 1 MiB (`eval::MAX_STRING_BYTES`) gives null, with a `runtime-error`.

## 4. Validation rules

`validate(&Value, &Json) -> Validation` in `rules.rs`, `genui_validate` over the C ABI. Section 5.4 of the spec.

Rules run in the key order of the rules object; the first failing rule is the result. Rules that are not an object: `valid`. Unknown rule names pass. An empty value is `null`, `""`, `[]` or `{}`: only `required` can fail on it, every other rule passes.

| Rule | Argument | Fails when |
| --- | --- | --- |
| `required` | On unless `false` or `null` | The value is empty |
| `email` | On unless `false` or `null` | Not a string matching `^[^\s@]+@[^\s@]+\.[^\s@]+$` |
| `url` | On unless `false` or `null` | Not a string `scheme://host...` with a non-empty host and no whitespace |
| `numeric` | On unless `false` or `null` | Not a number, and not a non-blank string whose `parseFloat` is a number |
| `minLength`, `maxLength` | Number (else skipped) | String length in UTF-16 code units, or array length, out of bounds. Other value types skip the rule |
| `min`, `max` | Number (else skipped) | `Number(value)` out of bounds. A value that reads NaN fails both |
| `pattern` | String (else skipped) | `new RegExp(pattern).test(String(value))` is false |

`pattern` is `unchecked` (never valid) when: the pattern is over 1,024 bytes; the pattern or the value has a character above U+FFFF; the pattern uses a construct whose Rust `regex` meaning could differ from ECMAScript (lookaround, backreferences, `\p`, and others; `js_pattern_to_rust`); it does not compile within 1 MiB or 64 nesting levels; or the value is an array or object. `unchecked` stops at that rule, so a later rule that would fail is not reached.

Result (`schema/validation-result.schema.json`):

```json
{"result": "valid"}
{"result": "invalid", "rule": "minLength"}
{"result": "unchecked", "rule": "pattern"}
```

## 5. Prompt options

`system_prompt(spec, options)` and `genui_prompt` (`prompt.rs`, `generate`). The options object is merged over the library spec (`{...spec, ...options}`), so options may also replace `root`, `components`, `componentGroups`, `functions` and `actions`. A null value means the default. Unknown keys are ignored. A known key of the wrong type, or options that are not an object or null, fail the call (`GENUI_ERR_JSON`, such as `library spec: invalid type: string "yes", expected a boolean`).

| Key | Type | Default | Effect |
| --- | --- | --- | --- |
| `tools` | `(string \| {name, description?, inputSchema?, outputSchema?})[]` | none | An "Available Tools" section |
| `toolCalls` | boolean | `tools` is non-empty | Query, Mutation, `@Run`, the tool workflow |
| `bindings` | boolean | `toolCalls` | `$variables`, `@Set`, `@Reset`, filters and forms (the filters section needs `toolCalls` too) |
| `builtinFunctions` | boolean | `toolCalls \|\| bindings` | Lists the built-in functions. Off with custom functions: they are listed alone |
| `builtinActions` | string[] | every step | The built-in action steps to document, a subset of `Run`, `ToAssistant`, `OpenUrl`, `Set`, `Reset` (`toolCalls` and `bindings` still apply). Without `ToAssistant` the implicit label send is not mentioned. Prompt only: rendering still returns every step. An unknown name fails the call. To reword a step, leave it out here and declare it in `actions` |
| `editMode` | boolean | false | The edit-mode section (patches by statement name, see `genui_merge`) |
| `inlineMode` | boolean | false | The inline-mode section |
| `preamble` | string | OpenUI's preamble | Replaces the first paragraph |
| `examples` | string[] | none | Under "## Examples" |
| `toolExamples` | string[] | none | After `examples`, under the same heading |
| `additionalRules` | string[] | none | `- rule` lines at the very end |
| `fence` | string | none | The info string of the code fence a program goes in, such as `ui`. The default preamble, the first-line rules and the edit-mode section then ask for the block, the inline-mode section names it, and the program of an example that shows no fence is printed in one. ASCII letters, digits, `-` and `_`; anything else, or `openui-js`, fails the call |

The output is byte for byte what OpenUI lang-core's `generateSystemPrompt` writes, except with `fence` or `builtinActions`, which lang-core does not have, and for a JSX library, whose prompt is genui's own and refuses `tools`, `toolCalls`, `editMode` and `fence`. Not supported: cloud mode (lang-core's config block for OpenUI's hosted service) is not ported. The C ABI prompts from the spec text it was given, so key order is kept.

## 6. C ABI reference

`crates/genui-ffi/include/genui.h`. Every fallible call returns `GENUI_OK` (0) or a code:

| Code | Name | Meaning |
| --- | --- | --- |
| 1 | `GENUI_ERR_INVALID_ARGUMENT` | A null pointer, text that is not UTF-8, or a value outside its allowed set |
| 2 | `GENUI_ERR_JSON` | A JSON argument did not parse, or the prompt spec or options have the wrong shape |
| 3 | `GENUI_ERR_LIBRARY` | The library spec was rejected (section 1) |
| 4 | `GENUI_ERR_LIMIT` | A stream push or a merge input would pass 512 KiB. Nothing changed |
| 5 | `GENUI_ERR_PANIC` | A panic was caught: a bug in genui. Native builds only; on wasm32 a panic is a trap |

After a non-zero code, `genui_last_error` on the same thread holds the message. Every function that returns a code clears it on entry, so read it before the next call on that thread.

Ownership: `const char *` arguments are borrowed for the call. A `char **out` receives a new string only on `GENUI_OK` (it is left untouched on failure); free it with `genui_string_free`. Handles are freed with their own free function. A library handle is immutable and shareable across threads; a stream is used by one thread at a time; a stream keeps its library alive, so freeing the library first is safe.

| Function | Arguments | Returns | Codes |
| --- | --- | --- | --- |
| `genui_abi_version()` | none | `uint32_t`, currently 2 | none |
| `genui_last_error(buf, cap)` | `buf` may be NULL | `size_t`: the message's full length in bytes. Copies at most `cap - 1` bytes plus a NUL | none |
| `genui_string_free(s)` | a string genui returned, or NULL | void | none |
| `genui_library_new(spec_json, out)` | spec JSON text; `GenuiLibrary **` | code | 1 (`out` or `spec_json` NULL, JSON `null`, not UTF-8), 2, 3, 5 |
| `genui_library_free(lib)` | handle or NULL | void | none |
| `genui_prompt(lib, options_json, out)` | `options_json` may be NULL | code; prompt text in `out` | 1, 2, 5 |
| `genui_render(lib, text, is_final, out)` | reply text; `is_final` false while streaming | code; render JSON in `out` | 1, 5. Oversized text is not code 4: it renders with a `limit-exceeded` entry |
| `genui_repair_prompt(lib, text, out)` | a finished reply | code; the next user message for the model, or an empty string when there is nothing to repair (errors that are not warnings, `error` diagnostics and undefined names; at most 8 listed) | 1, 5 |
| `genui_stream_new(lib, out)` | `GenuiStream **` | code | 1, 5 |
| `genui_stream_free(stream)` | handle or NULL | void | none |
| `genui_stream_push(stream, bytes, len)` | raw bytes; a UTF-8 sequence may be split across pushes; `len` 0 is a no-op | code | 1 (NULL `bytes` with `len > 0`, invalid UTF-8; nothing added), 4, 5 |
| `genui_stream_render(stream, out)` | | code; render JSON | 1, 5 |
| `genui_stream_finish(stream, out)` | | code; final render JSON. The next push starts a new reply and clears all state, host-set values included | 1 (the reply ends inside a UTF-8 sequence), 5 |
| `genui_stream_set_state(stream, name, value_json)` | `name` matching `^\$[A-Za-z0-9_]+$`; any JSON value | code. Later defaults never overwrite it | 1, 2, 5 |
| `genui_stream_set_env(stream, env_json)` | `{"nowMs", "offsets", "seed"}`, each optional (section 1, built-in library functions) | code. Replaces the whole environment, which then also holds for the next reply | 1 (NULL, an unknown key, a value out of range; nothing changed), 2, 5 |
| `genui_merge(current, patch, out)` | two program texts | code; merged text | 1, 4 (either over 512 KiB), 5 |
| `genui_validate(value_json, rules_json, out)` | value JSON, rules JSON | code; validation JSON | 1 (either NULL), 2, 5 |
| `genui_stream_tool_calls(stream, out)` | | code; `{"calls", "queries"}` (section 6.1 below). Empty before `finish`. Each call is returned once | 1, 5 |
| `genui_stream_tool_result(stream, id, result_json, error, out)` | a call's `id`; exactly one of `result_json` and `error` | code; Dispatch JSON. An unknown or superseded `id` is ignored | 1 (both or neither set), 2, 5 |
| `genui_stream_dispatch(stream, pointer, form, label, out)` | a JSON pointer into the last render's `root`, or NULL; the nearest form's name or NULL; the label sent when `pointer` is NULL | code; Dispatch JSON | 1 (the pointer names no action, or nothing renders), 5 |
| `genui_stream_invalidate(stream, statement)` | a `Query` statement name | code. An unknown name does nothing | 1, 5 |
| `genui_stream_set_field(stream, form, name, value_json, component_type)` | form name or NULL (page level); field name; any JSON; NULL or the host's field kind | code | 1, 2, 5 |

The WebAssembly build also exports `genui_alloc(len)` and `genui_dealloc(ptr, len)` (`src/wasm.rs`, not in the header); see [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html).

A push after `genui_stream_finish` starts a new reply, so only the new reply's bytes count toward the 512 KiB limit of `genui_stream_push`.

### 6.1 The runtime

genui still makes no call. The runtime says which tool calls are due and what a click produced; the host makes the calls and shows the events. A host that never calls these functions sees the same renders as before: `Query` references read their defaults and `Mutation` references read `{"status": "idle"}`.

A `ToolCall` is `{"id", "kind": "query" | "mutation", "statement", "tool", "args", "refresh"?}`. `refresh` is a query's interval in seconds; the host calls `genui_stream_invalidate` on that timer.

- **Queries** (spec 6.1). After `genui_stream_finish`, `genui_stream_tool_calls` returns the queries whose tool and arguments changed since their last request, once every query they read has a result. Call it after `finish`, after `set_state` (a `$variable` in a query's arguments refetches it), and use the `calls` every Dispatch carries. `queries` maps each requested query to `{"loading", "refetching", "error"}`. A result replaces the defaults in later renders; an error keeps the last good data; a result for superseded arguments is dropped. Queries that read each other get a `query-cycle` error on the final render and are never returned.
- **Clicks** (spec 6.3). `pointer` is the RFC 6901 pointer of an action value in `root`, as the host walked it (`/props/children/2/props/action`, or `/props/action/0` for one item of a plain list of actions). genui evaluates the tree again with the current state, so take the pointer from a render made after the last `set_state`. Steps run in order: `@Set` evaluates its value when it runs (so it sees an earlier `@Set` or a mutation's `data`), `@Reset` restores defaults, `@Run` of a query invalidates it, `@Run` of a mutation returns its `ToolCall` and suspends the remaining steps. `@ToAssistant`, `@OpenUrl` and custom actions become events.
- **Mutations** (spec 6.2). The answer sets the mutation's `{status, data, error}` to `success` or `error`. Success runs the remaining steps; an error stops them. A second `@Run` of a mutation still `loading` is refused with an error entry.
- **Forms** (spec 5.3). Which component is a form, and which field belongs to it, is the host's knowledge. Pass the nearest form's name to `genui_stream_set_field` and `genui_stream_dispatch`. Fields are kept as `{value, componentType}`. An event's `formState` is `{form: fields}` inside a form that has fields, else every `$variable` (plain) plus every page-level field and form.
- **Tool errors.** `error` is a message. One starting `tool-not-found:` reports that code, `mcp-error:` that one, anything else `tool-error`; the entry's `source` is `query` or `mutation`.

A Dispatch is `{"events": [...], "calls": [ToolCall], "errors": [LangError]}`. An event is `{"type", "humanFriendlyMessage", "params", "formName"?, "formState"}`: `type` is `continue_conversation` (`params.context` when given), `open_url` (`params.url`), or a custom action's name (`params` keyed by its param names).

A push after `finish` starts a new reply and clears tool results, suspended actions and fields with the rest of the state.

### ABI versioning

`ABI_VERSION` (`genui-ffi/src/lib.rs`), `GENUI_ABI_VERSION` (`genui.h`) and `ABI_VERSION` (`bindings/typescript/src/index.ts`) move together. They are bumped when a meaning or a JSON shape changes; a new function alone does not bump them. `crates/genui-ffi/tests/abi.rs` checks that the version and codes match the header and that exports equal declarations. The TypeScript wrapper refuses a module with another version at load (`GenuiError`, code 1). Swift exposes `Genui.abiVersion` (the linked library) and `Genui.expectedABIVersion` (the header it was built against) and leaves the comparison to the host.

## 7. Rust, C, Swift, TypeScript, Python and Go side by side

| Task | Rust (`genui-lang`) | C (`genui.h`) | Swift (`Genui`) | TypeScript (`genui`) | Python (`genui`) | Go (`genui`) |
| --- | --- | --- | --- | --- | --- | --- |
| ABI version | n/a | `genui_abi_version` | `Genui.abiVersion`, `Genui.expectedABIVersion` | `genui.abiVersion()`, `ABI_VERSION` | `g.abi_version()`, `ABI_VERSION` | `genui.ABIVersion()`, `genui.ExpectedABIVersion` |
| Load | n/a | link the static library | link `GenuiFFI.xcframework` | `await loadGenui(wasmBytes)` | `Genui(path)` (`ctypes`, the shared library from `build-lib.sh`) | link `libgenui_ffi.a` (cgo, `bindings/go/build.sh`) |
| Library | `Library::from_json(&str)`, `from_value(&Json)` | `genui_library_new` | `try GenuiLibrary(specJSON:)` | `genui.library(spec \| string)` | `g.library(spec \| str)` | `genui.NewLibrary(specJSON)` |
| Free | drop | `genui_library_free`, `genui_stream_free`, `genui_string_free` | `deinit` | `.free()` or `using` | `.close()`, `with`, or collection | `Close()`, finalizer as a safety net |
| Prompt | `system_prompt(&spec_json, &options)` (takes spec JSON, not `Library`) | `genui_prompt` | `lib.prompt(optionsJSON:)` | `lib.prompt(options?)` | `lib.prompt(options=None)` | `lib.Prompt(optionsJSON)` |
| One-shot render | `render(text, &lib, final_, &host)` returns `(Rendered, StateStore)` | `genui_render` | `lib.render(_:isFinal:)` (default true), `renderJSON` | `lib.render(text, isFinal = true)` | `lib.render(text, is_final=True)` | `lib.Render(text, isFinal)`, `RenderJSON` |
| Repair | `repair_prompt(text, &lib, &host)` returns `Option<String>` | `genui_repair_prompt` | `lib.repairPrompt(_:)` | `lib.repairPrompt(text)` | `lib.repair_prompt(text)` | `lib.RepairPrompt(text)` |
| Stream | `Stream::new()` | `genui_stream_new` | `lib.makeStream()` | `lib.stream()` | `lib.stream()` | `lib.NewStream()` |
| Push | `stream.push(&str)` | `genui_stream_push` (bytes) | `push(_:)`, `push(bytes:)` | `push(string \| Uint8Array)` | `push(str \| bytes)` | `Push(string)`, `PushBytes([]byte)` |
| Frame | `stream.render(&lib, &host)` | `genui_stream_render` | `render()` | `render()` | `render()` | `Render()`, `RenderJSON()` |
| End | `stream.finish(&lib, &host)` | `genui_stream_finish` | `finish()` | `finish()` | `finish()` | `Finish()`, `FinishJSON()` |
| User input | `stream.set_state(name, Value)` | `genui_stream_set_state` | `setState(_:valueJSON:)` | `setState(name, value)` | `set_state(name, value)` | `SetState(name, valueJSON)` |
| Clock, zone, seed | `StdHost::new(env)`, `set_env(env)` | `genui_stream_set_env` | `setEnv(now:timeZone:seed:)`, `setEnv(json:)` | `setEnv(env)`, `localEnv()` | `set_env(env)` | `SetEnv(envJSON)` |
| Read state | `stream.state()` | `state` in the render JSON | `RenderResult.state` | `RenderResult.state` | `RenderResult["state"]` | `RenderResult.State` |
| Due tool calls | `stream.tool_calls(&lib, &host)`, `query_status()` | `genui_stream_tool_calls` | `toolCalls()` | `toolCalls()` | `tool_calls()` | `ToolCalls()` |
| Tool answer | `stream.tool_result(&lib, &host, id, Ok(v) \| Err(msg))` | `genui_stream_tool_result` | `toolResult(id:resultJSON:)`, `toolError(id:message:)` | `toolResult(id, value)`, `toolError(id, message)` | `tool_result(id, value)`, `tool_error(id, message)` | `ToolResult(id, resultJSON)`, `ToolError(id, message)` |
| Click | `stream.dispatch(&lib, &host, pointer, form, label)` | `genui_stream_dispatch` | `dispatch(pointer:form:label:)` | `dispatch(pointer, { form, label })` | `dispatch(pointer, form=None, label=None)` | `Dispatch(pointer, form)`, `DispatchLabel(label, form)` |
| Refetch | `stream.invalidate(name)` | `genui_stream_invalidate` | `invalidate(_:)` | `invalidate(name)` | `invalidate(name)` | `Invalidate(name)` |
| Form field | `stream.set_field(form, name, Value, type)` | `genui_stream_set_field` | `setField(form:name:valueJSON:componentType:)` | `setField(form, name, value, type?)` | `set_field(form, name, value, component_type=None)` | `SetField(form, name, valueJSON, componentType)` |
| Merge | `merge(current, patch)` | `genui_merge` | `Genui.merge(current:patch:)` | `genui.merge(current, patch)` | `g.merge(current, patch)` | `genui.Merge(current, patch)` |
| Validate | `validate(&Value, &Json) -> Validation` | `genui_validate` | `Genui.validate(valueJSON:rulesJSON:) -> ValidationResult` | `genui.validate(value, rules)` | `g.validate(value, rules)` | `genui.Validate(valueJSON, rulesJSON) -> ValidationResult` |
| Functions of your own | `impl Host` | none | none | none | none | none |
| Errors | `LibraryError`; parse problems are entries | return codes + `genui_last_error` | `throws GenuiError` (`code`, `message`) | `throws GenuiError` (`code`) | raises `GenuiError` (`code`, `message`) | `*GenuiError` (`Code`, `Message`) |
| Result types | `Rendered`, `OpenUIError` | JSON text | `RenderResult`, `LangError`, `JSONValue` | `RenderResult`, `LangError`, `Json` | `TypedDict`s over plain dicts | `RenderResult`, `LangError`, `any` |

Rust-only: `Document` (parse once, render with your own state), `serialize` (a value back to program text), `PromptSpec`, `Value`. A Rust host that sends results to a webview builds the same JSON as `genui-ffi`'s `render_json`: `Rendered` serialized, plus `state` from `Value::to_plain_json`.

Binding differences:
- Swift decodes objects into `[String: JSONValue]`, so prop and state key order is lost. Use `renderJSON` when order matters.
- TypeScript reports a failed `genui_alloc` as `GenuiError` code 4, and a trap as code 5 after which the instance refuses every call.
- Python returns `json.loads` output unchanged (key order kept, nothing checked), and serializes calls on one handle with a lock ([Python](https://whit3rabbit.github.io/genui/python.html)).
- Swift's `validate` treats an unknown `result` as `.unchecked`; TypeScript casts the JSON. Go maps an unknown `result` to `Unchecked`, which is also `ValidationResult`'s zero value.
- Go decodes objects into `map[string]any` (order lost) and passes optional C strings as `""` for NULL; the `*JSON` methods keep the text. See [Go](https://whit3rabbit.github.io/genui/go.html).

Kotlin (`bindings/kotlin`, [Kotlin](https://whit3rabbit.github.io/genui/kotlin.html)) follows the Swift column with Kotlin names: `GenuiLibrary(specJson)`, `prompt(optionsJson)`, `render(text, isFinal)`, `renderJson`, `repairPrompt(text)`, `makeStream()`; on the stream `push(String | ByteArray)`, `render()`, `finish()`, `setState(name, valueJson)`, `toolCalls()`, `toolResult(id, resultJson)`, `toolError(id, message)`, `dispatch(pointer, form, label)`, `invalidate(statement)`, `setField(form, name, valueJson, componentType)`; `Genui.merge`, `Genui.validate`, `Genui.abiVersion` and `Genui.EXPECTED_ABI_VERSION`. Handles are freed with `close()` (`AutoCloseable`), errors are `GenuiException` (`code`, `rawCode`, `message`), and results are `RenderResult`, `LangError`, `JsonValue`. Unlike Swift, `JsonValue.Obj` keeps key order, and `validate` also maps an unknown `result` to `Unchecked`.
