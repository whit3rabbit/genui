# AGENTS.md: genui

genui implements OpenUI Lang 1.1 in Rust with a C ABI and bindings for Swift, TypeScript (WebAssembly), Python, Go and Kotlin.

[Documentation](https://whit3rabbit.github.io/genui/) · [Quickstart](https://whit3rabbit.github.io/genui/quickstart.html) · [Examples](https://whit3rabbit.github.io/genui/components.html) · [API reference](https://whit3rabbit.github.io/genui/api.html) · [Architecture](https://whit3rabbit.github.io/genui/architecture.html) · [Testing](https://whit3rabbit.github.io/genui/testing.html)

## Documentation

- Link readers to `https://whit3rabbit.github.io/genui/` and the relevant page or section. Use the lowercase HTML route from `site/layout.mjs`. Keep source paths in build commands and links to code, licenses and upstream projects.
- Keep `README.md` short. Include the use case, install commands and links to live examples. Refresh both themes in `docs/screenshots/` when the pictured examples change.
- Edit guides in `docs/*.md`, introductory pages in `site/*.md` and first-render snippets in `site/recipes/`. The build generates the sidebar, search index and downloadable Markdown. Never edit `target/pages/` by hand.
- Keep the [component catalog](https://whit3rabbit.github.io/genui/library.html) and [WASM picker](https://whit3rabbit.github.io/genui/wasm.html#component-library) in sync with `docs/libraries/intelligent-ui.json`. Update `site/catalog.mjs` and `site/assets/components.js` together. The five interactive cards use `site/examples/*.oui`.
- Run `sh bindings/typescript/build-wasm.sh`, `node site/build.mjs` and `node --test site/test.mjs` from the root. The [preview guide](https://whit3rabbit.github.io/genui/testing.html#11-documentation-site) covers prerequisites and local serving.
- GitHub Pages uses GitHub Actions. `.github/workflows/pages.yml` builds and tests relevant pull requests and deploys `target/pages/` from `main`. After publishing, check the Documentation run and the live pages you changed.

## 1. Invariants

1. **Model output is untrusted.** The core does no I/O, starts no threads, never makes a tool call and never opens a URL. Actions come back as data; the runtime (`runtime.rs`) runs a click's steps against genui's own state and returns host effects as events and tool calls as `ToolCall`s for the host to make. `genui-lang` is `#![forbid(unsafe_code)]`; `unsafe` lives only in `genui-ffi` and `genui-jni` (the JNI shim over it).
2. **Every input is bounded, and a limit should be an error, never a hang, a crash or silent truncation.** The constants are `MAX_SOURCE_BYTES`, `MAX_STATEMENTS`, `parser::MAX_DEPTH`, `parser::MAX_HEIGHT`, `eval::MAX_STEPS`, `eval::MAX_ARRAY`, `eval::MAX_STRING_BYTES` and `eval::MAX_EVAL_DEPTH`. Copying a value costs its size (`Value::size_capped`, which counts a string's length at one step per 64 bytes), so reusing a statement cannot multiply work for free. All `$state` defaults share one budget. A limit that cuts or drops something (`MAX_ARRAY`, `MAX_STRING_BYTES`, `MAX_DEPTH`) still adds an error entry. A new feature that loops or copies must charge the budget.
3. **Streaming equals parsing.** A stream re-parses the whole buffer on each render, so the finished result is exactly a batch render. Do not add incremental state that could make them differ.
4. **`unchecked` is never valid.** When a regex pattern's meaning could differ between ECMAScript and Rust's `regex`, the answer is `Validation::Unchecked`. Every binding keeps that as its own case.
5. **The WebAssembly module imports nothing.** A test fails on any import. Do not add a dependency that pulls in `wasm-bindgen`, `getrandom` or a clock.
6. **The JSON is the wire format.** The C ABI, the Swift, Kotlin, TypeScript and Go types and the Python `TypedDict`s all describe the same JSON (`Rendered` plus `state`). Change one and you change them all, plus `docs/API.md` (with its JSON Schemas in `docs/schema/`).
7. **Dependencies:** `genui-lang` has `serde`, `serde_json` (`preserve_order`: positional arguments map by schema key order), `indexmap` and `regex`. The bindings have none (no `wasm-bindgen`, no npm packages, no Swift packages, no Python packages: `ctypes` only; Kotlin uses Gradle's Kotlin plugin and `kotlin-test-junit` for tests only). Ask the owner before adding any.

## 2. Layout

| Path | What |
| --- | --- |
| `crates/genui-lang/src/` | `lexer`, `parser`, `prepare` (fences, comments), `document` (statements, entry, `Rendered`), `analyze` (validation against the library), `eval` (evaluator, budget, summary JSON), `library`, `rules` (validation rules, the regex translation), `stdfn/` (`StdHost`: the 59 Intelligent UI functions, the app's clock, zone and seed), `jsx/` (JSX pages: `parse` reads markup and the JavaScript subset, `lower` turns it into the same statements, `prompt`; chosen by the spec's `format` key) and `eval/js.rs` (its operations, `Expr::Js`), `prompt` (system prompt, port of lang-core's `prompt.ts`), `runtime` (`Stream::dispatch`, `tool_calls`, `tool_result`, form fields), `merge`, `serialize`, `value` (runtime values, `size_capped`, `string_cost`), `number` (ECMA-262 number conversions), `collate` (`@Sort`'s `localeCompare` approximation), `error` (the section 8.3 error object), `diagnostics` (what the parser dropped or cut), `repair` (the request that asks the model to fix it) |
| `crates/genui-lang/tests/` | `conformance.rs` (OpenUI fixtures), `prompt.rs`, `limits.rs`, `jsx.rs` (JSX and OpenUI pairs), `diagnostics.rs`, `state_defaults.rs`, `random.rs` (seeded random inputs; env `GENUI_RANDOM_CASES`, `GENUI_RANDOM_TRACE`, `GENUI_RANDOM_ONLY`) |
| `crates/genui-lang/tests/fixtures/` | Vendored from thesysdev/openui at commit `5d0d1f51`, MIT (`NOTICE.md`). [Re-vendor the fixtures](https://whit3rabbit.github.io/genui/testing.html#9-re-vendoring-the-openui-fixtures) instead of editing them. |
| `crates/genui-lang/tests/fixtures/intelligent-ui/`, `docs/libraries/` | Intelligent UI function recordings, examples and spec, from openui `b8aa7986` (MIT). Not in the published crate |
| `crates/genui-ffi/src/lib.rs` | The C ABI. Every entry point runs inside `guard` (`catch_unwind`, thread-local last error) |
| `crates/genui-ffi/src/wasm.rs` | `genui_alloc` and `genui_dealloc`, wasm builds only. Kept out of `lib.rs` because `tests/abi.rs` matches `lib.rs` exports against the header |
| `crates/genui-ffi/include/genui.h` | Hand-written header and contract. `tests/abi.rs` checks that exports equal declarations, and the version and codes; `tests/c_smoke.rs` compiles `tests/c/smoke.c` against it with `-Werror`; `tests/surface.rs` calls every entry point through the C symbols |
| `bindings/typescript/` | `src/index.ts` (loader and wrapper), `src/types.ts` (JSON types), `src/copilotkit.ts` (CopilotKit adapter, no React import), [React recipe](https://whit3rabbit.github.io/genui/copilotkit.html#3-the-react-recipe), `docs/patches/`, `build-wasm.sh`, `test/{genui,copilotkit}.test.ts` |
| `crates/genui-jni/src/lib.rs` | JNI entry points (`Java_io_github_whit3rabbit_genui_Native_*`) over the `genui_*` functions, a `cdylib`. Raw JNI through the function table by index, no `jni` crate |
| `bindings/kotlin/` | `src/main/kotlin/io/github/whit3rabbit/genui/{Genui,Types,Json,Native}.kt`, `build-native.sh` (`host`, `android`), `android-test.sh` (JUnit on ART), `src/test/.../GenuiTest.kt` |
| `bindings/swift/` | `Package.swift` (binary target `CGenui`), `build-xcframework.sh`, `Sources/Genui/{Genui,Types}.swift`, `Tests/GenuiTests` (Swift Testing) |
| `bindings/python/` | `genui/__init__.py` (`ctypes` loader and wrapper), `genui/_types.py` (JSON `TypedDict`s), `build-lib.sh` (shared library into `genui/`), `examples/eval_local.py` (scores a local model in each format, loopback only by default), `tests/{test_genui,test_eval_local}.py` (`unittest`) |
| `bindings/go/` | cgo over the C ABI: `genui.go` (cgo directives naming `<repo>/target/release/libgenui_ffi.a`, wrapper), `types.go` (JSON types), `build.sh`, `genui_test.go`. Not in CI yet |
| `.github/workflows/` | `ci.yml` (Linux and macOS checks), `pages.yml` (documentation), `publish.yml` (CI and crates.io on `v*` tags from `main`, using `CARGO_REGISTRY_TOKEN` if set or trusted publishing) |

## 3. Commands

Run before committing:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked -p genui-ffi --lib --target wasm32-unknown-unknown -- -D warnings
cargo test --locked
(cd bindings/typescript && npm test && npx --yes --package typescript@5.8.3 tsc -p .)
(cd bindings/swift && ./build-xcframework.sh && swift test --scratch-path "${TMPDIR:-/tmp}/genui-swift")
(cd bindings/python && ./build-lib.sh && python3 -m unittest discover -s tests -v)
(cd bindings/go && ./build.sh && go vet ./... && go test -count=1 -race ./...)
(cd bindings/kotlin && gradle test)
```

`npm run typecheck` needs a `tsc` on the path (the package installs none); the `npx` line is what CI runs. After touching `eval.rs`, `value.rs` or a limit, also run CI's release random pass:

```bash
GENUI_RANDOM_CASES=100000 cargo test --locked --release -p genui-lang --test random
```

Run the [Linux jobs locally](https://whit3rabbit.github.io/genui/testing.html#run-linux-jobs-locally) with `act -j <job>`. The `swift` job needs macOS.

Keep workflow docs in sync. `docs/TESTING.md` sections 10 to 12 cover CI, Pages and publishing. Update the relevant section and README links when changing a workflow.

## 4. Changing the C ABI

To add a function, change all of these in the same commit:
1. `#[no_mangle] pub unsafe extern "C" fn genui_*` in `lib.rs`, its body inside `guard`.
2. Its declaration and comment in `genui.h`. `tests/abi.rs` fails until both exist.
3. The `Exports` interface and a method in `bindings/typescript/src/index.ts`, and a test.
4. A method in `bindings/swift/Sources/Genui/Genui.swift`, and a test.
5. Its entry in `_SIGNATURES` and a method in `bindings/python/genui/__init__.py`, and a test.
6. A method in `bindings/go/genui.go`, and a test.
7. A `Java_io_github_whit3rabbit_genui_Native_*` function in `crates/genui-jni/src/lib.rs`, its `external` declaration in `bindings/kotlin/.../Native.kt`, a method in `Genui.kt`, and a test.
8. The [C ABI table](https://whit3rabbit.github.io/genui/api.html#6-c-abi-reference) in `docs/API.md` and the [export table](https://whit3rabbit.github.io/genui/wasm.html#exports) in `docs/WASM.md`.

Bump `ABI_VERSION`, `GENUI_ABI_VERSION`, `ABI_VERSION` in `index.ts`, `ABI_VERSION` in `bindings/python/genui/__init__.py`, and `EXPECTED_ABI_VERSION` in `bindings/kotlin/.../Genui.kt` when a meaning or a JSON shape changes. A new function alone does not bump it.

Ownership rules hold everywhere:
- Arguments are borrowed.
- Every returned string is freed with `genui_string_free`.
- Handles are freed with their own free function.
- Nothing returns a pointer into a handle's state.

## 5. Lessons

- **`c_char` is unsigned on aarch64 Linux and signed on macOS.** `ptr as *mut u8` passes clippy on a Mac and fails `unnecessary_cast` on Linux. Use `.cast::<u8>()`.
- **Cargo's output layout depends on the version.** Cargo 1.100 (CI's stable under `act`, 2026-12-06) put test binaries in `target/<profile>/build/<pkg>/<hash>/out/`; cargo 1.98 on the Mac still used `deps/`. Never derive an artifact path from `current_exe()`: `c_smoke.rs` reads it from `cargo build --message-format=json`. Rust 1.82 still uses the old layout, so only the stable job caught this.
- **`cargo test` does not rebuild the `staticlib`.** The C test builds it first, or it links a stale archive.
- **`serde_json::json!` is quadratic on deep trees.** It re-serializes subtrees. The evaluator's summary builds `Map`s directly (`obj`, `step_json`).
- **Stack depth.** A chain of 4000 statements, or a `@Set` that names its own statement, once overflowed the stack. `MAX_EVAL_DEPTH` and the `in_set_value` guard prevent it. `tests/limits.rs` runs on a 2 MiB thread to keep it so.
- **Regex translation.** Rust's `regex` accepts `a**`, and its `\d`, `\w`, `\s` and `\b` are Unicode-aware; ECMAScript's are ASCII (`\s` is its own set). The translation spells each out and refuses what it cannot match exactly. Add a case to the `rules.rs` tests for every construct you allow.
- **The prompt prints schemas in key order.** Re-encoding a spec through Foundation's `JSONSerialization` reorders keys and changes the prompt. Pass spec and options JSON through as text.
- **Node 22 `node --test dir/` finds no `.ts` files.** Pass the glob (`test/*.test.ts`).
- **On wasm32 a panic is a trap, not `GENUI_ERR_PANIC`.** `catch_unwind` cannot catch it. The TypeScript wrapper marks the instance dead after a `WebAssembly.RuntimeError`.
- **Memory grows and its buffer is replaced.** In TypeScript, take a new `Uint8Array` or `DataView` of `memory.buffer` after any call into the module.
- **The TypeScript leak test** compares `memory.buffer.byteLength` over 2,000 rounds of every call, the error paths included. A missed `genui_dealloc` or `genui_string_free` shows up there.
- **crates.io:** trusted publishing can be set up only for a crate that already exists, so the first publish of a new crate needs an API token. The names `openui` and `openui-lang` belong to other Rust implementations of OpenUI Lang. Do not confuse them with this one.
- **MSRV:** the lock resolves `indexmap` 2.14, which needs Rust 1.85. The MSRV job pins 2.7.1 in its own copy. Do not commit that pin.

### Core (`crates/genui-lang`)

- **A new `Evaluator` is a fresh 200,000-step budget and an empty memo.** Many defaults once multiplied the work this way (200 ran 2 million steps). Where one evaluator per statement is needed, carry the spend along with `with_steps_spent` and `steps_spent`, as `Document::initial_state_report` does.
- **Anything that grows a value must charge for the growth.** String `+` once cost one step whatever the length, and a 341-byte reply rendered 16 MiB. Charge `string_cost` for new string bytes, and `size_capped` for any value that enters from outside the evaluator (a host function's result, a `$state` read) or is kept for later (the loop variables in a `@Set` step). The first version of this fix missed the last two: a 20 KB reply then rendered 655 MB through `$state`, and a `@Set` in a nested `@Each` held 2 GB.
- **Work that is not a copy needs its own charge.** `@Sort` folded both strings on every comparison, unbudgeted: 100 strings of 32 KiB took 3.4 s with no error. Build per-item keys once and charge by length times the comparisons. Never call `slice::sort_by` with `@Sort`'s order: it is not total, and `sort_by` may panic (an abort in wasm); use `merge_sort` in `eval.rs`.
- **A size limit must not set `limit_hit`.** `limit_hit` stops every later `@Each`, so cutting one long array would empty the rest of the page. `Evaluator::size_limit` reports once per kind and carries on.
- **A redefined statement keeps its first position** (`IndexMap::insert`, `document.rs`): last definition wins in value, not in order. `MAX_STATEMENTS` counts distinct names.
- **`analyze::Checker::check` mirrors `Evaluator::check`.** A schema rule changed in one must change in the other.
- **`errors` is fixed by the OpenUI fixtures; genui's own findings go in `diagnostics`** (`diagnostics.rs`). A new way for the parser to ignore input needs an entry there, and `clean_fixtures_give_no_diagnostics` must stay green, or hosts would refuse good pages.
- **`validate` (the field rules) is never called by evaluation**, only by hosts (`rules.rs`).
- **Library functions and actions come from `schema.functions` / `schema.actions`**; the top-level `functions` / `actions` give only their prompt signatures (`library.rs`).
- **A spec without `schema.properties` turns every `$defs` entry into a component** (`Library::from_value`), so helper defs like `ActionExpression` become components and action props are refused. The fixture library depends on `properties`.
- **`schema` is the one required key.** `components[*].signature` is needed only by the prompt, so a spec `Library` accepts can still fail in `system_prompt` (`prompt.rs`, `SignatureSpec`).
- **Silent drops:** `"type": "integer"` accepts 1.5; `@Set` with a non-`$` target, `@ToAssistant()` with no argument and `@Run` with a string are dropped without an error (`eval.rs`). Decide on each before relying on it.
- **The runtime re-evaluates the tree on each `dispatch`** with the current state and tool results, then follows the JSON pointer. A pointer from a render older than the last `set_state` can name a different action or none. `@Set` values are evaluated when the step runs (spec 6.3), unlike the summary, which shows them at render time.
- **Tool results enter the evaluator through `ToolResults`** (`eval.rs`) and are charged with `copied` on every read, like `$state`. Never read them around `copied`.
- **A `Host` function whose work outgrows its argument and result sizes must charge it in `Host::cost`** (`@MovingAvg`, `@Update`), and must size a result before building it (`@Replace`, `@Pivot`, `@Bucket`).
- **`dispatch` evaluates the page again** to find the action, so a host with random values must repeat them: `begin_render` reseeds, `begin_steps` moves on.
- **`serde_json` reads floats to about one unit in the last place** (no `float_roundtrip` feature), so compare recorded numbers with a tolerance.
- **`query-cycle` is static** (`Document::query_cycles`), reported on final renders only, and `tool_calls` never returns those queries or the queries that read them.
- **`Stream` semantics:** a `push` after `finish` clears the buffer and every state value, user input included, with no signal. `render` after `finish` is non-final and hides the last statement's errors; re-render with `finish`. `Stream::push` has no size check (only the C ABI refuses chunks; a render past 512 KiB is one `limit-exceeded` entry). `set_state` does not validate the name, and nothing unsets a value, so a host implements `@Reset` from `Document::initial_state`.

- **Nesting is not the only way to a deep tree.** `a+1+1+1...` parses in a loop and gives a tree as tall as it is long; 40 KB of it overflowed the stack of 0.2.0 and aborted the host. Every loop that wraps the tree so far in a new node calls `Parser::grow` (`MAX_HEIGHT`), in `parser.rs` and in `jsx/parse.rs`.
- **JSX: refuse, never approximate.** What has no exact equivalent goes through `no(span, message)` in `lower.rs` and drops its element. Compare a new operation in `eval/js.rs` with Node before documenting it, charge the budget for what it builds, and teach nothing in `jsx/prompt.rs` that `lower.rs` refuses (`the_prompt_teaches_what_works`).
- **JSX locals contain a `#`** (`item#3`), which no written name can, so `walk_refs` and the unresolved list can tell them from statements. A recursive function in `lower.rs` gets one function per expression kind: one `match` with every arm inline took 4 MiB of stack in a debug build.

### C ABI and WebAssembly (`crates/genui-ffi`)

- **A push after `finish` counts only the new reply** toward 512 KiB (`Stream::is_finished`). It once counted the finished text too, so a valid chunk failed with `GENUI_ERR_LIMIT`.
- **`genui_render` never returns `GENUI_ERR_LIMIT`.** Oversized text is a render with one `limit-exceeded` entry; only push and merge refuse with code 4.
- **`genui_alloc` aligns to 8** because out slots are written as pointers (`*mut *mut c_char`). It was 1 before; dlmalloc hid that by returning 8-aligned blocks anyway, so the TypeScript alignment test passes either way and guards the promise only. Keep `genui_dealloc`'s layout equal to `genui_alloc`'s.
- **`is_final` is a Rust `bool`.** A wasm host passing anything but 0 or 1 is undefined behaviour; nothing checks it.
- **The module declares no memory maximum**, and a host cannot add one to a memory the module defines. Only the engine caps it. Running out of memory inside a call traps.
- **The wasm build is many times slower than native** (6.2 s against 0.14 s on a 100-statement program the budget stops, [measured 2026-12-06](https://whit3rabbit.github.io/genui/wasm.html#4-security-properties)). The budget counts steps, not time, so time limits must come from the host (a Worker it can terminate).
- **Pointers come back to JavaScript as signed `i32`.** Past 2 GiB they are negative; use `>>> 0` on every pointer or length a call returns (`alloc` and `check` in `bindings/typescript/src/index.ts`). Slots are read with `getUint32`, which is already unsigned.
- **A Rust host re-exporting the C ABI must `pub use genui_ffi;`**, or its staticlib contains none of the `genui_*` symbols.

### Bindings

- **Node 22 type stripping does not support `using`**, and does not strip under `node_modules`. Tests and examples use `try`/`finally` with `free()`; the `.ts` package exports work only from a symlinked install. Next.js (Turbopack) is the opposite: it needs a copied `file:` install ([Next.js setup](https://whit3rabbit.github.io/genui/copilotkit.html#2-install-nextjs)). A consumer's `tsc` needs `allowImportingTsExtensions` and `esnext.disposable`.
- **`build-wasm.sh` copies from `<repo>/target`** and ignores `CARGO_TARGET_DIR`.
- **A SwiftPM path dependency's identity is the folder name**: consumers write `.product(name: "Genui", package: "swift")`.
- **`build-xcframework.sh` deletes the xcframework before rebuilding.** A concurrent `swift build` of a dependent package then fails with "does not contain a binary artifact".
- **Use `swift test --scratch-path <tmp>`** to keep `.build` out of a checkout other sessions share.
- **Python loads a `cdylib` the manifest does not declare.** `build-lib.sh` uses `cargo rustc --crate-type cdylib`, like `build-wasm.sh`, and `cargo test` does not rebuild it. Every function needs `argtypes`/`restype` in `_SIGNATURES`: without them `ctypes` passes and returns pointers as 32-bit `int`.
- **Swift `JSONValue`:** numbers are `Double` (integers past 2^53 lose precision) and `.object` is a `Dictionary` (prop and state order is lost). Decoding failures throw `DecodingError`, not `GenuiError`.
- **Go: the last error is per OS thread**, and a goroutine can move between threads between two cgo calls. `call` in `genui.go` holds `runtime.LockOSThread` from the C call to the `genui_last_error` read; keep every new call inside it. `go test` never rebuilds the Rust archive (run `build.sh`, and `-count=1` so a cached pass is not reused).
- **JNI (`crates/genui-jni`)** calls JNI through the function table by index (`GET_ARRAY_LENGTH = 171` and so on). The indices are fixed by the JNI specification; count them from the JDK's `jni.h`, not by a naive split of the NDK's, whose comments hold a `;` and shift every later entry by one.
- **Kotlin strings cross JNI as UTF-8 `byte[]`**, never `jstring` (modified UTF-8 differs for NUL and non-BMP characters). An unpaired surrogate is refused, since `encodeToByteArray()` would otherwise replace it.
- **Kotlin data classes generate their own `toString`**, overriding the sealed parent's: `JsonValue` writes JSON through `toJson()`, not `toString()`.
- **Kotlin overloads:** inside `GenuiStream`, a top-level `dispatch(json)` loses to the member `dispatch(pointer, ...)`. The decoders are named `decode*`.
- **NUL:** every C-string argument refuses a NUL in every binding, but `push` sends bytes with a length, so a NUL in a pushed chunk reaches the parser.
- **Tauri:** `pub` `#[tauri::command]` functions cannot live in the crate root `lib.rs` (E0255); `OpenerExt::open_url` from Rust ignores the opener capability scope, so the host's own `https` check is the only one ([Tauri actions](https://whit3rabbit.github.io/genui/rust.html#actions-are-data)).

### Tests

- **`GENUI_RANDOM_ONLY=N` with N at or above `GENUI_RANDOM_CASES`** runs nothing and passes. Re-vendoring fixtures changes what the even case numbers generate, so copy a failing input into a test, not just its number.
- **An unchecked validation result counts as "partial" in `conformance.rs`**, not a failure. Read the `--nocapture` summary after touching `rules.rs`.
- **The 100,000-case random pass runs in release**, where overflow checks are off; only the 3000 debug cases check them.
- **The binding conformance tests compare error codes only**, not `statementId`; level 2 (`interactions.json`) runs in Rust (`conformance.rs`, `interactions`), Swift and TypeScript; the binding replays find components from the statement text in `input.oui`. See [known gaps](https://whit3rabbit.github.io/genui/testing.html#8-known-gaps).
