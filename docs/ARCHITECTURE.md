# Architecture

How genui turns a model's reply into the JSON a host draws, and where to look when you change it. Paths are relative to the repository root; `file:line` references were checked against the tree this was written from and drift as the code moves. The rules that must hold are in [AGENTS.md](../AGENTS.md); the JSON shapes and error codes are in the [API reference](https://whit3rabbit.github.io/genui/api.html); the tests are in [Testing](https://whit3rabbit.github.io/genui/testing.html).

## Layers

```mermaid
flowchart TD
    subgraph hosts[Hosts]
        R[Rust / Tauri backend]
        C[C, C++]
        S[Swift package<br/>bindings/swift]
        T[TypeScript<br/>bindings/typescript]
    end
    subgraph ffi[genui-ffi]
        H[include/genui.h<br/>hand-written C ABI]
        L[src/lib.rs<br/>guard, handles, JSON in and out]
        W[src/wasm.rs<br/>genui_alloc, genui_dealloc]
    end
    subgraph core[genui-lang, forbid unsafe]
        P[prepare, lexer, parser]
        D[document: Document, Rendered]
        A[analyze: static checks]
        E[eval: Evaluator, budget, summary]
        X[library, rules, prompt, merge, serialize]
    end
    R --> core
    C --> H --> L --> core
    S -->|GenuiFFI.xcframework, static lib| H
    T -->|genui_ffi.wasm, no imports| L
    T --> W
```

- `genui-lang` is the whole language. It is `#![forbid(unsafe_code)]` (`crates/genui-lang/src/lib.rs:20`) and depends only on `serde`, `serde_json`, `indexmap` and `regex`.
- `genui-ffi` exposes the C ABI. The Kotlin binding reaches it through the `genui-jni` shim. These two crates contain the workspace's `unsafe` code.
- Swift, TypeScript, Python, Go and Kotlin use the same C functions and decode the same JSON (AGENTS.md invariant 6).

## The pipeline

One render goes through these stages. The entry points are `genui_lang::render` (`lib.rs:53`, batch) and `Stream::render` / `Stream::finish` (`lib.rs:91`, `lib.rs:96`). Both end in `Document::parse` followed by `Document::render`.

| Stage | Code | What it does |
| --- | --- | --- |
| Size check | `Document::parse`, `document.rs:78` | Text over `MAX_SOURCE_BYTES` becomes one fatal `limit-exceeded` error. Nothing is parsed, nothing is truncated. |
| Prepare | `prepare::prepare`, `prepare.rs:7` | Spec section 1.2. Takes the last `]]>openui:content` section if markers are present, extracts fenced code (skipping `openui-js` blocks, preferring blocks whose first line starts a statement), strips `//` and `#` comments outside strings, trims. |
| Lex | `lexer::lex`, `lexer.rs:63` | Never fails: an unknown character is skipped. Reports `unterminated_string` when the text ends inside a string. |
| Split | `parser::split`, `parser.rs:89` | Cuts tokens into `RawStatement`s at newlines outside brackets. A newline does not end a statement while a ternary is open, while its `:` waits for an operand, or when the next line starts with `?`. Unmatched closing brackets are skipped. |
| Parse | `parser::parse_statement`, `parser.rs:201` | `name = expression` to `(String, Expr)`, or `None`. Missing closers at the end of a statement are implied (`Parser::close`). Tokens after a complete expression are ignored. `foo(x)` and `Count(x)` without `@` are references whose arguments are dropped (section 1.5). |
| Document | `Document::parse`, `document.rs:69` | Statements into an `IndexMap` by name. Assigns `Kind` (`Value`, `State` for `$name`, `Query`, `Mutation`). Runs the static checks. |
| Analyze | `analyze::Checker`, `analyze.rs:41` | Validation against the `Library` (below). Only for completed statements, or all of them once `final_`. |
| State | `Document::initial_state`, `document.rs:169` | State defaults (below). |
| Evaluate | `Document::render`, `document.rs:246` | Picks the entry, evaluates it with an `Evaluator` (`eval.rs:65`) in `Mode::Render`, computes orphans and unresolved names, summarizes. |
| Summary | `Evaluator::summarize`, `eval.rs:667` | Appendix B JSON: `{type, props}` for components, `{actions: [{action, args}]}` for actions, `{"$binding": "$name"}` for bound props. Null props are left out. |

The result is `Rendered` (`document.rs:55`): `root`, `errors`, `unresolved`, `orphans`, `incomplete`, `diagnostics`. It has no `state` field. The FFI adds `state` when it writes JSON (`render_json`, `crates/genui-ffi/src/lib.rs:141`), using `Value::to_plain_json`, where elements and actions become `null` and a binding becomes its name. Rust hosts get the `StateStore` beside the `Rendered` instead.

### Statements and the entry

- **Last definition wins.** A later statement with the same name replaces the earlier one's expression. `IndexMap::insert` keeps the position of the first definition, which only matters for iteration order (state defaults, fallback entry search).
- **A streaming tail never replaces a finished definition.** A statement that is neither completed nor closed on its own (`needed_closing`) is dropped if a completed statement of that name exists (`document.rs:105`). Without this, `a = Card("x")` followed by a half-written `a = Card(` would blank `a` mid-stream.
- **`MAX_STATEMENTS` counts distinct names**, checked after each insert (`document.rs:129`). Redefining one name repeatedly does not count again; source size bounds that.
- **Entry choice** (`document.rs:258`): the statement named `root`; otherwise the first `Value` statement whose expression is a call to the library's `root` component (`fallback_entry`, `document.rs:238`). The fallback renders with a `no-root` warning. With `final_` and no entry, or an entry that does not evaluate to a component, the `no-root` is an error.
- **Orphans** are `Value` statements not reachable from the entry. Reachability starts from the entry plus every `State`, `Query` and `Mutation` statement (`analyze::reach`, `analyze.rs:380`), so their references are never orphans. Without an entry there are no orphans.
- **Unresolved** is the union of names the evaluator could not find or that closed a cycle, plus referenced names with no statement anywhere in the reachable graph.

A library with `"format": "jsx"` replaces the steps from Prepare to Parse with `jsx::parse` (`jsx/parse.rs` reads markup and JavaScript in one pass, `jsx/lower.rs` turns it into the same `(name, Expr)` statements). What OpenUI Lang cannot say is `Expr::Js`, evaluated in `eval/js.rs`; no OpenUI text can produce one. Everything from the static checks on is shared. See [JSX pages](https://whit3rabbit.github.io/genui/jsx.html).

## Streaming

A `Stream` (`lib.rs:62`) keeps the raw buffer and re-parses all of it on every `render`. There is no incremental parser state, so the last `finish` is exactly `render(text, final_ = true)`. That is invariant 3 in AGENTS.md, and the reason the random tests can render every prefix of every fixture and compare the end with a batch render.

What changes between a streaming render and the final one is the `final_` flag:

- **Statement boundaries.** While streaming, a statement followed by a newline and nothing else is not yet completed: the next line's first token (for example a `?` continuing a ternary) could still extend it (`parser.rs:126`). The last statement is completed only when `final_` (`parser.rs:181`).
- **`incomplete`** is true when the last statement ended inside a string or an open bracket and was closed implicitly (`document.rs:93`). It is a hint to the host that the tail is a guess.
- **Errors of a statement still streaming are not reported** (`document.rs:149`). Checks that depend on a whole value wait for `final_`: `enum` membership (`analyze.rs:244`, `eval.rs:415`), literal argument checks for library functions and actions (`analyze.rs:95`), and every `runtime-error` from `Evaluator::runtime_error` (`eval.rs:542`).
- **`no-root`** is only reported when `final_`. A reply with text but no statements is `parse-failed` only when `final_` (`document.rs:139`).

A push after `finish` starts a new reply: buffer, state and user-set names are cleared (`lib.rs:76`, spec section 4 rule 7).

## State

`StateStore` is `IndexMap<String, Value>` keyed by `$name` with the `$` (`lib.rs:50`).

- **Defaults** come from `Document::initial_state`: each `$name = expr` statement is evaluated in program order with `Mode::Default`, in which library functions, actions and `Query`/`Mutation` references read as null (`eval.rs:58`). A default can read earlier defaults through the store. Every `$name` referenced anywhere but never declared is added as null.
- **User values** are written by the host with `Stream::set_state` (`lib.rs:107`, `genui_stream_set_state` over the C ABI). The name goes into `Stream::user`. On each render the defaults are recomputed from the current text and only user-set names are copied over them (`render_with`, `lib.rs:112`). Defaults of a truncated statement are therefore replaced when the full statement arrives, while user input survives every re-parse.
- `Document::state_over` (`document.rs:229`) is the batch equivalent: keep every key of a previous store. `Stream` does not use it.
- **genui never changes state on its own.** `@Set` and `@Reset` come back as action steps for the host to run:
  - `Set` summarizes as `["$name", value]`. The value is an `Expr` evaluated at summary time with the `@Each` variables captured when the action was built (`Step::Set`, `value.rs:44`; `Evaluator::set_value`, `eval.rs:752`).
  - `Reset` summarizes as the list of target names. To reset, the host needs the default: there is no C call that drops a user-set value, so a host restores the default itself (for example from a fresh `genui_render` of the same text).
- **Bindings.** A prop is bindable when the component's signature prints it as `name: $binding<...>` (`library::bindable_props`, `library.rs:309`). A `$name` argument in a bindable position becomes `Value::Binding` and summarizes as `{"$binding": "$name"}`; elsewhere it reads the current value. A binding fits any slot (`Evaluator::check_typed`): the schema describes the bound value, which the host reads from `state` and must check itself. A computed argument that fails its slot adds a runtime `type-mismatch` on a final render (`Evaluator::type_mismatch`); a literal one was already reported by the analyzer, so it is not reported twice.

## Limits and the evaluation budget

Every limit produces an error entry, never a hang or a panic (AGENTS.md invariant 2). `tests/limits.rs` covers the source size, the step budget, nesting, reference fan-out, long reference chains (on a 2 MiB stack), a `@Set` that contains itself, string doubling, a long literal repeated by `@Each`, many `$state` defaults, and an array past 10,000 items.

| Constant | Value | Checked at | When hit |
| --- | --- | --- | --- |
| `document::MAX_SOURCE_BYTES` | 512 KiB | `Document::parse` (`document.rs:78`); `genui_stream_push` before appending (`ffi lib.rs:370`; after `finish` only the new reply counts); `genui_merge` (`ffi lib.rs:477`) | Fatal `limit-exceeded`, root null. Over the C ABI a push returns `GENUI_ERR_LIMIT` and the chunk is not added. |
| `document::MAX_STATEMENTS` | 4096 | `Document::parse` (`document.rs:143`) | Fatal `limit-exceeded`. |
| `parser::MAX_DEPTH` | 96 | `Parser::expr` and `Parser::unary` (`parser.rs:305`, `parser.rs:379`) | The statement is skipped, with a `limit-exceeded` entry naming it once the statement is complete or the render is final (`document.rs`). |
| `parser::MAX_HEIGHT` | 512 | `Parser::grow` (`parser.rs`), from `binary` and `postfix` | As `MAX_DEPTH`. A chain such as `a+1+1...` parses in a loop but gives a tree as tall as it is long, which overflowed the stack when it was walked or dropped. |
| `eval::MAX_STEPS` | 200,000 | `Evaluator::charge` (`eval.rs:140`) | One `runtime-error`; everything after evaluates to null. |
| `eval::MAX_EVAL_DEPTH` | 128 | `Evaluator::eval` (`eval.rs:263`) | Same `runtime-error`; that value is null. |
| `eval::MAX_ARRAY` | 10,000 | `Evaluator::array` (`eval.rs:350`), `Evaluator::each` (`eval.rs:711`) | The array stops growing, with one `runtime-error` (`Evaluator::size_limit`, `eval.rs:162`). Evaluation goes on. |
| `eval::MAX_STRING_BYTES` | 1 MiB | string `+` (`eval.rs:389`) | That string is null, with one `runtime-error`. Evaluation goes on. |
| `rules::MAX_PATTERN_LEN` | 1024 chars | `pattern_matches` (`rules.rs:164`) | `Validation::Unchecked`. |
| `rules::MAX_PATTERN_PROGRAM` | 1 MiB | `RegexBuilder::size_limit` and `dfa_size_limit` (`rules.rs:169`), plus `nest_limit(64)` | Build fails, `Unchecked`. |

How the budget is charged:

- **One step per expression node.** `eval_inner` calls `tick` first (`eval.rs:276`).
- **Strings cost their length.** A string literal and the result of string `+` cost one step per 64 bytes (`value::string_cost`, `value.rs:67`), on top of the node's own step.
- **Copies cost their size.** A memoized statement value, a `$state` read, an `@Each` loop variable, the loop variables a `@Set` step keeps (`locals_size`), or a host function's result is charged before it is handed out: `Evaluator::copied` (`eval.rs:233`) charges `Value::size_capped(left)` (`value.rs:75`) before cloning. `size_capped` counts nodes plus a string's length cost, and stops counting at the remaining budget, so sizing a huge value is itself bounded and a value that does not fit is never cloned (it reads as null). This is what keeps `b = [a, a, a, ...]`, `c = [b, b, b, ...]` linear instead of exponential.
- **Memo.** A `Value` statement is evaluated once per `Evaluator` and memoized (`eval.rs:224`), unless evaluating it met a cycle, because such a value depends on where it was reached from.
- **Depth across statements.** `MAX_EVAL_DEPTH` counts `eval` nesting through references too, so a chain of 4000 statements each wrapping the next stops at 128 levels instead of overflowing the host's stack.
- **`@Set` inside its own value.** Summarizing a `Set` step evaluates its value, which may contain the same button and so the same `Set`. `in_set_value` (`eval.rs:84`, `eval.rs:785`) makes a nested `Set` summarize its value as null.
- **`@Each` stops early** once the limit is hit (`limit_hit`, `eval.rs:724`).
- **`$state` defaults share one budget.** `Document::initial_state_report` (`document.rs:233`) creates an evaluator per default, each with an empty memo, but passes the steps spent along (`with_steps_spent`), so all defaults together get 200,000 steps. Once it runs out, later defaults are null and one `runtime-error` names the default where it stopped. A default cut by a size or depth limit is stored as cut, so its error is reported here too, naming the default (`Evaluator::limit_errors`); the render only reads the stored value. `Document::render` then has its own 200,000 steps.
- **Size limits do not stop evaluation.** `MAX_ARRAY` and `MAX_STRING_BYTES` report once per kind and leave `limit_hit` unset, so one long list does not empty every later `@Each`.

## The Library

`Library::from_json` / `from_value` (`library.rs:66`) reads OpenUI's library spec:

- **Components** are the keys of `schema.properties` (or of `schema.$defs` when there is no `properties`), each looked up in `schema.$defs`. Signatures and descriptions come from the top-level `components` map, the description falling back to the def's own.
- **Functions and actions** come from `schema.functions` and `schema.actions` (each entry's `params` object and optional `returns`), with signatures from the top-level `functions` and `actions` maps.
- **Positional arguments map to `properties` in key order** (`params_of`, `library.rs:285`). That is why `serde_json` is built with `preserve_order`; a host that re-encodes the spec through a map that sorts keys changes what every argument means (and the prompt, see AGENTS.md lessons).
- `required`, `default` and `bindable` are per param. A required param with a `default` is not reported missing.
- **Slots** (`Library::slot`, `library.rs:199`): a `$ref` to a component (or `anyOf`/`oneOf` of only component refs) is a `Component` slot; a ref to `ActionExpression`, a library action or a built-in action is an `Action` slot that accepts anything in 1.0; an empty schema is `Any`; anything else is `Typed`. `$ref`s to non-component defs are followed up to 8 levels (`resolve`).
- **Reserved names** (built-ins, `Query`, `Mutation`, `Action`, `true`, `false`, `null`) and a name that is both a component and a function are rejected (`check_names`).

`Library` keeps only what checking and evaluation need. The FFI keeps the original spec JSON next to it (`LibInner`, `ffi lib.rs:129`) because the prompt reads fields `Library` drops.

## Static validation

`Checker::walk` (`analyze.rs:78`) reports `parser`-source errors without evaluating anything:

- `unknown-component`, `unknown-function` (with the available names as the hint);
- `excess-args`, `missing-required`, `null-required`, `type-mismatch` against params (`Checker::params`, `analyze.rs:169`), with a `Signature: ...` hint;
- `inline-reserved` for `Query` or `Mutation` anywhere but the whole right side of a statement.

Only literals are typed statically (`SVal::of`, `analyze.rs:301`); a reference or a computed value is left to evaluation, where a value that does not fit its schema is dropped (`Evaluator::check`, `eval.rs:398`) and a component missing a required prop becomes `Value::Dropped`, which renders nothing and is left out of arrays. `Checker::check` mirrors `Evaluator::check`: change them together.

## Evaluation details worth knowing

- **Built-ins** (`Evaluator::builtin`, `eval.rs:591`) follow JavaScript coercions from `value.rs` and `number.rs` (ECMA-262 `ToNumber`, `Number::toString`, `IsLooselyEqual`). `@Sort` compares strings with `collate::SortKey`, an approximation of ICU root collation for Latin text, not ICU itself. It builds one key per item and sorts with its own stable `merge_sort`, because its order (numbers as numbers, everything else as text) is not total and `slice::sort_by` may panic on that. Each item costs one step plus its key's `string_cost` times about log2(n).
- **Library functions** go to `Host::call_function` (`eval.rs:31`) with params bound by position and checked; a result that does not match `returns` is a `runtime-error`. `NoHost` returns an error for every call; `StdHost` (`stdfn/`) implements the 59 Intelligent UI functions. In `Mode::Default` functions are not called at all.
- **Custom actions** become `Step::Custom` only when every argument is valid (section 6.3); otherwise the action is empty.
- **`Query`** reads its third argument (defaults) when referenced; **`Mutation`** reads `{status: "idle", data: null, error: null}` (`eval.rs:150`). Neither ever fetches.

## Validation rules and the regex translation

`rules::validate` (`rules.rs:20`) checks a field value against a rules object, rules in key order, and is called by the host (`genui_validate` over the C ABI), not by the evaluator. It returns `Valid`, `Invalid(rule)` or `Unchecked(rule)`.

`pattern` must mean what `new RegExp(pattern).test(String(value))` means in JavaScript, but runs on Rust's `regex` so matching is linear time (no catastrophic backtracking on model-written patterns). `js_pattern_to_rust` (`rules.rs:181`) rewrites the pattern:

- `\d`, `\w`, `\s` and their negations are spelled out as ECMAScript's ASCII sets (`\s` as ECMAScript's own whitespace list, which excludes U+0085). `\b` and `\B` become ASCII word boundaries. `.` excludes the four ECMAScript line terminators.
- `\xHH` and `\uHHHH` become `\x{...}`. Characters that are literal in ECMAScript but syntax in `regex` (`[`, `&`, `~` in a class, stray `{`, `}`, `]`) are emitted as `\x{...}` escapes.
- A quantifier on a quantifier (`a**`) is refused: ECMAScript rejects it, `regex` accepts it.
- Refused, returning `None`: lookaround, backreferences, `\0`, `\c`, `\p`, any other escaped letter or digit, `[]` and `[^]`, `--` inside a class, a pattern or subject with characters beyond U+FFFF (ECMAScript without `u` sees them as two code units), patterns over the size limits.

`None` becomes `Validation::Unchecked`. It exists because "we could not check this" must never read as "valid" (invariant 4): every binding exposes it as its own case. Add a test in `rules.rs` for every construct you allow.

## Edit-mode merge

`merge(current, patch)` (`merge.rs:12`, section 7) works on source text:

1. Both inputs go through `prepare`, `lex` and `split` with `final_ = true`; each statement keeps its exact source slice.
2. Patch statements replace current ones by name (keeping the original position); `name = null` deletes.
3. If a `root` exists, statements not reachable from `root`, `$` state statements, `Query` and `Mutation` are dropped (those three kinds are always kept).
4. The kept slices are joined with newlines.

Call it once the patch has finished streaming: a half-written `root` would prune statements. `merge` itself has no size check; `genui_merge` checks both inputs against `MAX_SOURCE_BYTES`, and a Rust caller should do the same.

## The system prompt

`system_prompt(library, options)` (`prompt.rs:109`) is a port of lang-core's `generateSystemPrompt` in `prompt.ts`, byte for byte (tested in `tests/prompt.rs`). It is a separate path from `Library`: `PromptSpec::from_json` merges `{...library, ...options}` as raw JSON (null keys mean default) and deserializes that (`prompt.rs:91`). It reads component signatures, groups, functions, actions, tools and the mode flags, not `schema`. OpenUI's cloud mode is not ported. Option details are in the [API reference](https://whit3rabbit.github.io/genui/api.html).

## genui-ffi over the core

`crates/genui-ffi/src/lib.rs`, declared by hand in `crates/genui-ffi/include/genui.h`:

- **`guard`** (`lib.rs:57`) wraps every fallible entry point: it clears the thread's last error, runs the body under `catch_unwind`, and maps a panic to `GENUI_ERR_PANIC`, because unwinding into C is undefined behaviour.
- **Errors** are an `int` code plus a thread-local message (`LAST_ERROR`), read with `genui_last_error`, which reports the full length so a caller can size its buffer.
- **Handles.** `GenuiLibrary` holds an `Arc<LibInner>` (the `Library` plus the spec JSON). A `GenuiStream` clones that `Arc`, so freeing the library while a stream is open is safe. A library is immutable and may be shared across threads; a stream is used by one thread at a time.
- **UTF-8 across pushes.** `genui_stream_push` takes bytes. `take_utf8` (`lib.rs:304`) keeps an incomplete trailing sequence (at most 3 bytes) in `pending` for the next push and refuses invalid UTF-8 without changing anything. `genui_stream_finish` refuses to end inside a sequence.
- **Host callbacks are not exposed.** Every FFI render uses a `StdHost`: one per stream, with the environment from `genui_stream_set_env`, and an empty one for `genui_render`. A function it does not know evaluates to null with a `runtime-error`.
- `wasm.rs` adds `genui_alloc` and `genui_dealloc`, only in wasm builds, so a JavaScript host can place arguments and result slots in the module's memory. It is a separate file so `tests/abi.rs` can match `lib.rs` exports against the header.

The bindings sit on that ABI without native code of their own:

- **Swift** (`bindings/swift`): `build-xcframework.sh` builds the static library for each Apple target into `GenuiFFI.xcframework`, exposed as the binary target `CGenui`; `Sources/Genui/Genui.swift` wraps the handles in classes whose `deinit` frees them, and `Types.swift` decodes the JSON. See [Swift](https://whit3rabbit.github.io/genui/swift.html).
- **Kotlin** (`bindings/kotlin`): `crates/genui-jni` is a `cdylib` whose JNI entry points call the `genui_*` functions of `genui-ffi`'s `rlib`; strings cross as UTF-8 `byte[]`. `GenuiLibrary` and `GenuiStream` are `AutoCloseable`, and `Json.kt` reads the JSON without a dependency. See [Kotlin](https://whit3rabbit.github.io/genui/kotlin.html).
- **TypeScript** (`bindings/typescript`): `genui_ffi.wasm` is instantiated with an empty import object (`src/index.ts:74`), so it has no way to reach the network, files, timers or the page. A panic on `wasm32-unknown-unknown` is a trap, not `GENUI_ERR_PANIC`; the wrapper marks the instance dead after a `WebAssembly.RuntimeError`. See [TypeScript](https://whit3rabbit.github.io/genui/typescript.html) and [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html).

Rules for changing the ABI (all five places in one commit, when to bump `ABI_VERSION`) are in AGENTS.md section 4.

## What is deliberately absent

- **No I/O, threads, clocks or randomness** in either crate. `StdHost` takes the time, the zone and a seed from the app. The wasm module imports nothing, and a test fails if it does.
- **The runtime makes no call.** `Stream::dispatch` (`runtime.rs`) runs a click's steps: `@Set` and `@Reset` write the stream's state, `@ToAssistant`, `@OpenUrl` and custom actions become events, and `@Run` of a mutation returns a `ToolCall` and suspends the rest of the plan until `Stream::tool_result`. A query `@Run` invalidates it.
- **`Query` and `Mutation` never fetch.** `Stream::tool_calls` lists the queries due (after `finish`, arguments changed, every query they read has a result, not in a `query-cycle`). The host's results live in `ToolResults` (`eval.rs`), which references read instead of the defaults; mutations read `{status, data, error}` from it, else idle.
- **No host callbacks over the C ABI.** Functions other than the built-in library ones need a Rust `Host`.
- **No automatic validation.** Rules are checked when the host calls `validate`.

## Extension points

- **`Host`** (`eval.rs:31`) is the only callback into the host: implement `call_function` to give library functions a body. It runs synchronously inside evaluation, in `Mode::Render` only. Its result is checked against `returns` and charged by its size. Work that grows faster than the sizes of the arguments and the result must be charged through `cost`. `begin_render` and `begin_steps` tell a host with random values when it must repeat them and when it may draw new ones: `dispatch` evaluates the page again to find the action, so both evaluations must agree.
- **The library spec** decides components, props, positional order, bindable props, functions and actions without code changes.
- **Prompt options** shape the system prompt (`PromptSpec`).
- **`serialize`** (`serialize.rs:9`) writes an evaluated tree back as one `root` statement (section 9.2); splitting named statements back out is not done.

A new feature that loops, recurses or copies must charge the budget (`tick`, `charge`, `copied`) and come with a case in `tests/limits.rs`.
