# AGENTS.md: genui

genui is OpenUI Lang 1.0 in Rust, with a C ABI and bindings for Swift and TypeScript (WebAssembly). Users and the public API are in [README.md](README.md). This file holds the rules and the lessons for changing it.

## 1. Invariants

1. **Model output is untrusted.** The core does no I/O, starts no threads, and never runs an action or fetches a `Query` or `Mutation`. Actions come back as data. `genui-lang` is `#![forbid(unsafe_code)]`; `unsafe` lives only in `genui-ffi`.
2. **Every input is bounded, and a limit is an error, never a hang, a crash or silent truncation.** The constants are `MAX_SOURCE_BYTES`, `MAX_STATEMENTS`, `parser::MAX_DEPTH`, `eval::MAX_STEPS`, `eval::MAX_ARRAY` and `eval::MAX_EVAL_DEPTH`. Copying a value costs its size (`Value::size_capped`), so reusing a statement cannot multiply work for free. A new feature that loops or copies must charge the budget.
3. **Streaming equals parsing.** A stream re-parses the whole buffer on each render, so the finished result is exactly a batch render. Do not add incremental state that could make them differ.
4. **`unchecked` is never valid.** When a regex pattern's meaning could differ between ECMAScript and Rust's `regex`, the answer is `Validation::Unchecked`. Every binding keeps that as its own case.
5. **The WebAssembly module imports nothing.** A test fails on any import. Do not add a dependency that pulls in `wasm-bindgen`, `getrandom` or a clock.
6. **The JSON is the wire format.** The C ABI, the Swift types and the TypeScript types all describe the same JSON (`Rendered` plus `state`). Change one and you change all three, plus the README's JSON section.
7. **Dependencies:** `genui-lang` has `serde`, `serde_json` (`preserve_order`: positional arguments map by schema key order), `indexmap` and `regex`. The bindings have none (no `wasm-bindgen`, no npm packages, no Swift packages). Ask the owner before adding any.

## 2. Layout

| Path | What |
| --- | --- |
| `crates/genui-lang/src/` | `lexer`, `parser`, `prepare` (fences, comments), `document` (statements, entry, `Rendered`), `analyze` (validation against the library), `eval` (evaluator, budget, summary JSON), `library`, `rules` (validation rules, the regex translation), `prompt` (system prompt, port of lang-core's `prompt.ts`), `merge`, `serialize` |
| `crates/genui-lang/tests/` | `conformance.rs` (OpenUI fixtures), `prompt.rs`, `limits.rs`, `random.rs` (seeded random inputs; env `GENUI_RANDOM_CASES`, `GENUI_RANDOM_TRACE`, `GENUI_RANDOM_ONLY`) |
| `crates/genui-lang/tests/fixtures/` | Vendored from thesysdev/openui at commit `5d0d1f51`, MIT (`NOTICE.md`). Do not edit; re-vendor. |
| `crates/genui-ffi/src/lib.rs` | The C ABI. Every entry point runs inside `guard` (`catch_unwind`, thread-local last error) |
| `crates/genui-ffi/src/wasm.rs` | `genui_alloc` and `genui_dealloc`, wasm builds only. Kept out of `lib.rs` because `tests/abi.rs` matches `lib.rs` exports against the header |
| `crates/genui-ffi/include/genui.h` | Hand-written header and contract. `tests/abi.rs` checks that exports equal declarations, and the version and codes; `tests/c_smoke.rs` compiles `tests/c/smoke.c` against it with `-Werror` |
| `bindings/typescript/` | `src/index.ts` (loader and wrapper), `src/types.ts` (JSON types), `build-wasm.sh`, `test/genui.test.ts` |
| `bindings/swift/` | `Package.swift` (binary target `CGenui`), `build-xcframework.sh`, `Sources/Genui/{Genui,Types}.swift`, `Tests/GenuiTests` (Swift Testing) |
| `.github/workflows/` | `ci.yml` (jobs `test`, `msrv`, `typescript` on Linux; `swift` on macOS; callable by `publish.yml`), `publish.yml` (crates.io on `v*` tags, trusted publishing) |

## 3. Commands

Run before committing:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked -p genui-ffi --lib --target wasm32-unknown-unknown -- -D warnings
cargo test --locked
(cd bindings/typescript && npm test && npm run typecheck)
(cd bindings/swift && ./build-xcframework.sh && swift test)
```

The Linux CI jobs also run under `act`; the commands are in the README's CI section. Run each job with `-j <job>`: the `swift` job needs macOS and cannot run there.

## 4. Changing the C ABI

To add a function, change all of these in the same commit:
1. `#[no_mangle] pub unsafe extern "C" fn genui_*` in `lib.rs`, its body inside `guard`.
2. Its declaration and comment in `genui.h`. `tests/abi.rs` fails until both exist.
3. The `Exports` interface and a method in `bindings/typescript/src/index.ts`, and a test.
4. A method in `bindings/swift/Sources/Genui/Genui.swift`, and a test.
5. The README's function list, if any.

Bump `ABI_VERSION`, `GENUI_ABI_VERSION`, and `ABI_VERSION` in `index.ts` when a meaning or a JSON shape changes. A new function alone does not bump it.

Ownership rules hold everywhere:
- Arguments are borrowed.
- Every returned string is freed with `genui_string_free`.
- Handles are freed with their own free function.
- Nothing returns a pointer into a handle's state.

## 5. Lessons

- **`c_char` is unsigned on aarch64 Linux and signed on macOS.** `ptr as *mut u8` passes clippy on a Mac and fails `unnecessary_cast` on Linux. Use `.cast::<u8>()`.
- **Cargo's output layout changed.** Newer cargo puts test binaries in `target/<profile>/build/<pkg>/<hash>/out/`, not `deps/`. Never derive an artifact path from `current_exe()`: `c_smoke.rs` reads it from `cargo build --message-format=json`. Rust 1.82 still uses the old layout, so only the stable job caught this.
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
