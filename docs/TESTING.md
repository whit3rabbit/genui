# Testing genui

How genui is tested, and how to run, extend and debug each suite. What the code does is in [Architecture](https://whit3rabbit.github.io/genui/architecture.html); the C ABI in the [API reference](https://whit3rabbit.github.io/genui/api.html); the bindings in [Swift](https://whit3rabbit.github.io/genui/swift.html), [TypeScript](https://whit3rabbit.github.io/genui/typescript.html) and [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html).

## 1. The suites

Times were measured on 2026-12-06 on an Apple M4 Max (14 cores), macOS, cargo and rustc 1.98.1, Node 22.22.3, Xcode 27.2 (Swift 6.4.2). "Cold" is a build into an empty `CARGO_TARGET_DIR`; "warm" is a re-run with nothing changed. Linux, Windows and GitHub's runners will differ.

| Suite | Protects | Run it alone | Time here | Needs |
| --- | --- | --- | --- | --- |
| `genui-lang` unit tests (51, in `src/`) | Lexer, parser depth limit, fence and comment handling, JS number formatting, collation, the ECMAScript regex translation | `cargo test --locked -p genui-lang --lib` | under 0.1 s | Rust |
| `tests/conformance.rs` (6) | OpenUI 1.0 level 1 fixtures, streaming equals parsing, every prefix renders | `cargo test --locked -p genui-lang --test conformance` | 0.3 s | Rust |
| `tests/prompt.rs` (15) | System prompt byte-identical to lang-core | `cargo test --locked -p genui-lang --test prompt` | under 0.1 s | Rust |
| `tests/limits.rs` (21) | Every limit is an error, not a hang, crash or truncation | `cargo test --locked -p genui-lang --test limits` | 1.4 s (debug) | Rust |
| `tests/jsx.rs` (14) | A JSX page and its OpenUI Lang twin give the same `root` | `cargo test --locked -p genui-lang --test jsx` | 0.2 s | Rust |
| `tests/diagnostics.rs` (12) | What the parser dropped is reported, and clean fixtures report nothing | `cargo test --locked -p genui-lang --test diagnostics` | under 0.1 s | Rust |
| `tests/state_defaults.rs` (4) | `$state` defaults | `cargo test --locked -p genui-lang --test state_defaults` | under 0.1 s | Rust |
| `tests/random.rs` (3), default 3000 cases | No panic, hang or unbounded output on garbage | `cargo test --locked -p genui-lang --test random` | 0.5 s (debug) | Rust |
| `tests/random.rs`, CI pass | Same, 100,000 cases | `GENUI_RANDOM_CASES=100000 cargo test --locked --release -p genui-lang --test random` | 3.0 s run; 8.2 s cold including the release build | Rust |
| `genui-ffi` unit test (1, `src/lib.rs`) | A UTF-8 character split across two pushes | `cargo test --locked -p genui-ffi --lib` | under 0.1 s | Rust |
| `tests/abi.rs` (3) | `genui.h` declares exactly what `lib.rs` exports; version and error codes agree | `cargo test --locked -p genui-ffi --test abi` | under 0.1 s | Rust |
| `tests/surface.rs` (12) | Every C entry point, called from Rust through the same symbols | `cargo test --locked -p genui-ffi --test surface` | under 0.1 s | Rust |
| `tests/c_smoke.rs` (1) | The header compiles as C11 with `-Werror`, links against the static library, and drives a reply | `cargo test --locked -p genui-ffi --test c_smoke` | 0.3 s warm | A C compiler (`cc` or `$CC`) |
| Doc test (1, `genui-lang/src/lib.rs`) | The crate-level example compiles and runs | `cargo test --locked -p genui-lang --doc` | 0.2 s | Rust |
| Whole workspace | All of the above except the long random pass | `cargo test --locked` | 3.1 s warm, 8.4 s cold; 144 tests | C compiler |
| TypeScript (34) | The wasm module imports nothing, 49 conformance cases, prompt, streaming, errors, no leaks, 8-aligned buffers; the CopilotKit adapter (17) | `cd bindings/typescript && npm test` | 0.7 s warm; the wasm build alone is 11 s cold | `wasm32-unknown-unknown` target, Node 22.18 or later |
| TypeScript types | `tsc` over `src/` | `cd bindings/typescript && npm run typecheck` (CI: `npx --yes --package typescript@5.8.3 tsc -p .`) | 1.0 s | `tsc` (5.8.3 here) |
| Kotlin (14) | The same 49 conformance cases, prompt, streaming, the runtime, errors, the JSON reader, through JNI | `cd bindings/kotlin && gradle test`; on a device or emulator `./android-test.sh` | 1 to 2 s warm | JDK 17, Gradle 9; for Android the NDK, `adb` and the Android Rust targets ([Kotlin](https://whit3rabbit.github.io/genui/kotlin.html)) |
| Swift (13) | The same 49 conformance cases, prompt, streaming, errors through the xcframework | `cd bindings/swift && ./build-xcframework.sh && swift test` | `swift test` 2 to 3 s; the xcframework script 1.7 s warm, its two release builds 9.4 s cold | macOS, Xcode 16 or later, `aarch64-apple-darwin` and `x86_64-apple-darwin` targets |

All of these passed on the date above. The `--locked` flag matches CI: a stale `Cargo.lock` fails instead of being rewritten.

Before committing, run the list in [AGENTS.md](../AGENTS.md) section 3 (fmt, clippy for the host and for wasm32, the tests, both bindings).

## 2. Conformance harness (`crates/genui-lang/tests/conformance.rs`)

### Discovery

`conformance_1_0` loads `tests/fixtures/1.0/library.json` once, then walks every folder of `tests/fixtures/1.0/` (an area), and every folder inside it (a case), both sorted by name. The case id is `<area>/<case>`. Nothing is listed by hand: a new case folder is run on the next `cargo test`. There are 59 cases today.

Custom function `@Upper(text)` is declared in the fixture library without code, so the harness supplies it through `TestHost`. Any other custom function fails with `unknown`.

### What a case is, in the order `run_case` checks

1. **`validation.json`** (only `state/005-validation-rules`): each `{ rules, value, valid }` goes through `validate`, and only pass or fail is compared. An `Unchecked` result makes the whole case `PARTIAL`, see the gap in section 8.
2. **`chunks.json`** (the 4 `streaming/` cases): every chunk is pushed into a `Stream` and rendered (each render must not panic), then the stream is finished. The finished text is parsed and compared with `expected.json`, and so is a batch parse of the joined chunks. Both must match: that is invariant 3 in AGENTS.md, "streaming equals parsing".
3. **`patch.oui`** (the 5 `editing/` cases): `merge(input, patch)`, then the merged text is parsed and compared. `statements` is the list of names at column 0 followed by `=` (not `==`), read from the merged text.
4. **Otherwise** `input.oui` is parsed and compared. A case whose id contains `-roundtrip-` (only `grammar/010-roundtrip-tree`) also serializes the rendered root with `serialize`, parses that text again, and expects the same `root`.

`interactions.json` (level 2: clicks, typing, tool results) is replayed by `interactions` in the same file, through `Stream::dispatch`, `set_state`, `set_field`, `tool_calls` and `tool_result`. Its test renderers find a component by its statement's type and first argument, take the form name from the nearest `Form`, and answer tool calls from the case's `tool` interactions (a missing tool is `tool-not-found`). `interaction_harness_runs_and_detects_a_wrong_expectation` checks that all 12 cases run and that a changed event, state value or tool call fails.

### How results are compared

`canonical` renders the document with its initial state and builds `{ root, errors: [{code, statementId}], errorObjects, unresolved, orphans, incomplete, state }`. `compare` follows `fixtures/1.0/README.md`:

| Key | Rule |
| --- | --- |
| `root`, `incomplete` | Exact |
| `errors` | Same length, and a multiset match where each expected entry claims one actual entry that agrees on the keys it lists. Entries listing more keys claim first. An entry without `statementId` matches any statement |
| `unresolved`, `orphans` | As sets |
| `state` | Exact, only when `expected.json` has it |
| `statements` | Exact, only when present (editing cases) |
| `errorObjects` | Each expected object claims an actual error that agrees on its listed keys. `message` and `hint` are never listed |

The test prints `FAIL <id>` with one line per differing key and its expected and actual value, then `<n> cases, <f> failed, <p> partial`. It asserts only that `failed` is 0. See the output with:

```bash
cargo test --locked -p genui-lang --test conformance -- --nocapture
```

### The other tests in the file

- `harness_detects_a_wrong_expectation`: changes `root`, `errors`, `unresolved`, `orphans` and `incomplete` one at a time in `errors/012-validate-array-elements` and checks `compare` notices. This is what keeps the harness able to fail.
- `every_prefix_renders`: every character prefix of every `input.oui`, `patch.oui` and joined `chunks.json`, parsed as unfinished and rendered. It must not panic and must render more than 1000 prefixes.
- `worked_example_frames_have_no_errors`: Appendix A of the spec. After every chunk of `streaming/001-worked-example`, no errors and a root object.

### What each area covers

From each area's `README.md` in the fixtures:

| Area | Cases | Covers |
| --- | --- | --- |
| `actions` | 10 | Action order and shape, lone action vs `Action([...])`, query and mutation defaults. All but `011` also have `interactions.json` |
| `editing` | 5 | Edit-mode merge: replace, append, delete by name, removing what `root` no longer reaches, fenced patches |
| `entry` | 7 | Which statement renders: `root`, else the first call of the root component with `no-root` |
| `errors` | 12 | Removing the smallest broken unit, with the right code and statement |
| `evaluation` | 9 | Statement kinds, references and cycles, operator coercion, built-ins, custom functions |
| `grammar` | 7 | Fences, comments, string and number lexing, minus signs, precedence, the serialization round trip |
| `state` | 5 | Auto-declared `$names`, bindings, form scope (with `interactions.json`), validation rules |
| `streaming` | 4 | Chunked text equals batch text, Appendix A |

### What the Swift, TypeScript and Python suites run

`bindings/typescript/test/genui.test.ts` ("conformance program cases render as expected") `bindings/swift/Tests/GenuiTests/GenuiTests.swift` (`conformanceProgramCases`) and `bindings/python/tests/test_genui.py` (`Conformance.test_program_cases`) walk the same folders and skip a case that:

| Skipped when | Cases | Why |
| --- | --- | --- |
| No `input.oui` (it has `chunks.json`) | 4 | Streaming is covered by the Rust harness |
| Has `patch.oui` | 5 | Editing is covered by the Rust harness |
| Has `validation.json` | 1 | No program to render |

That leaves 49 (TypeScript prints `# 49 cases`, Python `49 conformance cases`; `@Upper` is one of genui's built-in library functions; the Swift test prints no count). All three assert at least 30 ran. They compare `root`, `incomplete`, `unresolved` and `orphans` as sets, error codes as a sorted list, and `state` when expected. They do not compare `statementId` or `errorObjects`, and do not run the round trip.

## 3. Random inputs (`crates/genui-lang/tests/random.rs`)

No fuzzing dependency. A xorshift64* generator seeded per case: case `n` uses seed `0x9E3779B97F4A7C15 ^ (n + 1)`, so case `n` is the same input whatever the total count.

- **Even cases:** a fixture `input.oui` (seeds are every `input.oui` under `fixtures/1.0`, sorted by text) with 1 to 4 random edits on character boundaries: insert a token, delete up to 11 characters, or duplicate up to 39.
- **Odd cases:** "soup", up to 59 tokens from `TOKENS` (operators, quotes, escapes, keywords, `@Each(`, `Query(`, component calls, fences, `]]>openui:`, comments, `é`, an emoji, U+2028).

`check` runs on each input: `prepare`; parse, initial state and render both unfinished and finished; serialize the finished root and parse it again; stream it in three chunks and finish; drive the runtime (`runtime`: answer every tool call with its own arguments, every third with an error, click up to 16 actions found in the tree, at most 64 answers); `merge` it with a fixed patch. The runtime step draws no random numbers, so case `n` is still the same input. It fails on a panic, on a rendered root over 64 MiB, or when one case takes 5 seconds or more.

| Variable | Effect |
| --- | --- |
| `GENUI_RANDOM_CASES=<n>` | Run cases `0..n`. Default 3000 |
| `GENUI_RANDOM_TRACE=1` (any value) | Print `case <n>` before generating each case and `input <text>` before checking it, to stderr |
| `GENUI_RANDOM_ONLY=<n>` | Check only case `n`. Must be below `GENUI_RANDOM_CASES`: `GENUI_RANDOM_ONLY=5000` with the default 3000 checks nothing and passes |

### Reproducing and minimising a failure

A panic is caught and reported as `case <n> failed: <message>` with the input. Then:

1. Re-run that case alone, with output shown:
   ```bash
   GENUI_RANDOM_CASES=<n+1> GENUI_RANDOM_ONLY=<n> \
     cargo test --locked -p genui-lang --test random -- --nocapture
   ```
2. Copy the input into a new test (section 7) and shrink it by hand: delete statements, then arguments, while it still fails. Keep the smallest one.
3. Fix, and keep the test. `tests/limits.rs` `set_value_that_contains_its_own_action_terminates` is one that came from case 8450.

**A stack overflow is not a panic.** It aborts the whole test process before `catch_unwind` can name the case: you get `thread ... has overflowed its stack` and no case number. Run with `GENUI_RANDOM_TRACE=1` and `--nocapture`; the last `case`/`input` lines printed are the culprit. Then reproduce it on a small stack (section 4).

Release vs debug: CI's long pass runs with `--release`, which turns off debug assertions and integer overflow checks. The default 3000 cases in `cargo test` run in debug and do check them.

The fixture seeds are part of the input: adding or changing a fixture `input.oui` changes what the even case numbers generate, so an old case number may no longer reproduce after a re-vendor. Copy the input into a test, not just the number.

## 4. Limits (`crates/genui-lang/tests/limits.rs`)

One test per bound in AGENTS.md invariant 2, using a two-component library:

| Test | Limit |
| --- | --- |
| `oversized_reply_is_refused_whole` | `MAX_SOURCE_BYTES`: `limit-exceeded`, null root |
| `runaway_evaluation_stops_with_runtime_error` | Step budget: three nested `@Each` over 100 items, `runtime-error` within 10 s |
| `deep_nesting_drops_the_statement` | Parser depth: 10,000 nested brackets drop that statement with a `limit-exceeded` naming it; the rest renders |
| `long_operator_chains_are_refused` | `MAX_HEIGHT`: 500 KB of `+1`, `.b`, `[0]` and the like, on a 2 MiB stack |
| `jsx_input_is_bounded` | JSX pages of 500 KB in every shape that nests, chains or repeats, on a 2 MiB stack, each render under 10 s |
| `jsx_growth_is_budgeted` | JSX methods that build large values: each gives a `runtime-error` and less than 4 MiB |
| `reference_fan_out_is_linear` | 40 statements each referencing the next twice (2^40 paths) finish within 10 s |
| `long_reference_chain_stops_with_runtime_error` | `MAX_EVAL_DEPTH`: a 4000-statement chain |
| `set_value_that_contains_its_own_action_terminates` | The `in_set_value` guard |
| `string_doubling_is_bounded` | String length: 30 doublings stay under 2 MiB of output, with a `runtime-error` |
| `a_long_literal_repeated_by_each_is_bounded` | String cost: a 100 KB literal in a 1000-item `@Each` runs out of steps instead of producing 100 MB |
| `state_defaults_share_one_budget` | 100 defaults of about 10,000 steps each: one `runtime-error`, the first default set, the last null |
| `an_array_past_the_limit_is_reported` | `MAX_ARRAY`: a 10,001-item literal gives a `runtime-error` |
| `a_state_read_costs_its_size` | A 16 KiB default read once per item of a 10,000-item `@Each` runs out of steps |
| `a_set_inside_each_pays_for_its_loop_variables` | `@Set` in a nested `@Each` is charged for the loop variables it keeps |
| `a_default_cut_by_a_size_limit_is_reported` | Array and string limits inside defaults name the default |
| `a_deep_default_does_not_claim_the_budget_ran_out` | A default past `MAX_EVAL_DEPTH` reports depth; later defaults still evaluate |
| `a_deep_statement_still_streaming_is_not_reported_yet` | The parser depth error waits for the statement to complete or the final render |
| `sorting_long_strings_is_budgeted` | 100 strings of 32 KiB: `runtime-error` within 1 s (was 3.4 s in release, no error) |
| `sorting_many_short_rows_fits_the_budget` | 10,000 short rows sort with no error |
| `sort_with_a_mixed_order_keeps_every_item` | A non-total order neither panics nor loses items (passed before the fix too; a guard) |

`long_operator_chains_are_refused`, `jsx_input_is_bounded`, `long_reference_chain_stops_with_runtime_error` and `set_value_that_contains_its_own_action_terminates` run on a thread with a 2 MiB stack (`small_stack` or `on_small_stack`, `2 << 20`). That is Rust's default for spawned threads and smaller than a typical host main thread, so a recursion that grows with input fails here before it fails in an app. A test for anything recursive belongs on such a thread.

## 5. FFI tests (`crates/genui-ffi/tests/`)

### `abi.rs`

Reads `include/genui.h` and `src/lib.rs` as text (`include_str!`).
- `GENUI_ABI_VERSION` and every `GENUI_OK` / `GENUI_ERR_*` `#define` equal the Rust constants.
- The set of names after `extern "C" fn ` in `lib.rs` equals the set of `genui_*(` names preceded by a space or `*` in the header, and there are at least 15.

`genui_alloc` and `genui_dealloc` live in `src/wasm.rs`, compiled only for `target_family = "wasm"`. They are not in the header, so if they were in `lib.rs` this test would fail. Keep wasm-only exports in `wasm.rs`.

### `surface.rs`

Calls every entry point from Rust: bad and valid library specs with `genui_last_error`, prompt and render, a stream with a split UTF-8 character and user state, the size limit on `genui_stream_push` (and that a push after `finish` counts only the new reply), merge and validate (including `unchecked`), and null handles and null output pointers. Each of the 22 exports is called here or in `abi.rs`.

### `c_smoke.rs` and `tests/c/smoke.c`

1. `cargo test` refreshes only the `rlib`, so the test runs `cargo build -p genui-ffi --lib --message-format=json-render-diagnostics` itself (with `--release` when the test was built without debug assertions) and never links a stale archive.
2. It reads the archive path (`libgenui_ffi.a`, or `genui_ffi.lib` on Windows) from the `compiler-artifact` messages. It never derives the path from its own executable: AGENTS.md notes that newer cargo moved test binaries out of `deps/`. With cargo 1.98.1 here they were still in `target/debug/deps/`; reading cargo's messages works with either layout.
3. It compiles `smoke.c` with `$CC` (default `cc`), `-std=c11 -Wall -Wextra -Werror`, `-I include`, and the archive, into `CARGO_TARGET_TMPDIR`.
4. Extra link flags for Rust's std: macOS `-lc -lm`; Linux `-lgcc_s -lutil -lrt -lpthread -lm -ldl -lc`. No flags are added on Windows, and it has never run there. If a link fails after a toolchain change, compare with `cargo rustc -p genui-ffi --lib -- --print native-static-libs`.
5. It runs the program with `fixtures/1.0/library.json` and expects exit 0 and the single line `ok`. A failing `CHECK` prints its line and `genui_last_error`.

Without a C compiler the test fails; it never skips.

## 6. Binding tests

### TypeScript (`bindings/typescript/test/genui.test.ts`)

`npm test` runs `build-wasm.sh` (`cargo rustc --profile wasm --target wasm32-unknown-unknown --crate-type cdylib`, then a copy into the folder), then `node --test test/*.test.ts`. Node 22.18 or later runs `.ts` directly. Pass the glob: Node 22 `node --test test/` finds no `.ts` files.

- The module's import list is `[]` (AGENTS.md invariant 5) and the ABI version is 2.
- The 49 conformance cases (section 2).
- Streaming split inside a UTF-8 character equals a batch render; user state survives; actions are data; the prompt is byte-identical to `expected-prompt.txt`.
- Errors carry code and message and leave the instance usable; a double `free` is safe; freeing the library before its stream is safe.
- **Leak test** ("memory stays flat across many calls"): a separate instance runs 50 warm-up rounds of every call (error paths included), records `memory.buffer.byteLength`, runs 2,000 more and requires the same length. A missed `genui_dealloc` or `genui_string_free` grows memory. Memory grows in 64 KiB pages and the allocator reuses free space, so a leak of a few bytes per round might not cross a page in 2,000 rounds; a leaked string or handle per call does.
- Level 2: every `interactions.json` case (12) replays as in section 2, and a changed state value, tool call, event or `formName` fails.
- `genui_alloc` returns 8-aligned buffers for sizes 0 to 100. This passed with the old alignment of 1 too (the allocator aligns anyway), so it guards the contract, not a reproduced bug.

`test/copilotkit.test.ts` (17 tests) covers `src/copilotkit.ts` with a fake host, without React or CopilotKit:

- Every character prefix of a program, split inside an escape and inside an emoji, ends in the batch render; text that shrinks or goes missing keeps a valid frame; frames are throttled by cost and the final one is never skipped.
- A click sends state and form values; links open only over `https:`; queries and mutations reach only their own allowlist; host failures land in the snapshot.
- `free` with a frame or a tool call pending, and memory flat over many replies.

The React recipe in [CopilotKit](https://whit3rabbit.github.io/genui/copilotkit.html) is **not** in CI: it needs React and CopilotKit. It ran in a clone of OpenIntelligentUI on 2026-12-18. Re-run it there after changing `copilotkit.ts` or the recipe, which is also in `docs/patches/openintelligentui.patch`: keep the two equal.

`build-wasm.sh` copies from `target/wasm32-unknown-unknown/wasm/` under the repo root, so it does not follow `CARGO_TARGET_DIR`.

### Swift (`bindings/swift/Tests/GenuiTests/GenuiTests.swift`)

Swift Testing, 13 tests. `build-xcframework.sh` builds release static libraries for both macOS architectures, joins them with `lipo`, and adds iOS slices only when `aarch64-apple-ios` and `aarch64-apple-ios-sim` are installed (here they are not: "macOS slice only"). Re-run it after any Rust change: `swift test` links the xcframework as it is.

Covered: ABI version, the 49 conformance cases, a split UTF-8 stream equals batch, user state and actions as data, prompt byte-identity, merge and validate (including `unchecked`), error codes, a stream outliving its library, the runtime entry points, and the 12 level 2 cases with a check that a changed expectation fails. The prompt test passes no options, unlike the Rust and TypeScript tests (`{ tools: spec.tools }`): the options merge over the spec, which already holds `tools`, and re-encoding them through `JSONSerialization` would reorder keys. There is no leak test on the Swift side.

### Python (`bindings/python/tests/test_genui.py`)

`unittest`, 18 tests, and 2 in `test_eval_local.py`: `./build-lib.sh && python3 -m unittest discover -s tests -v` in `bindings/python`. `build-lib.sh` builds `genui-ffi` with `cargo rustc --release --crate-type cdylib` and copies the shared library next to the package; re-run it after any Rust change.

Covered: ABI version, the 49 conformance cases, prompt byte-identity (spec as text and as a dict), a split UTF-8 stream equals batch, user state, actions as data, merge and validate (including `unchecked`), the runtime test of the TypeScript and Swift suites, error codes, NUL and lone-surrogate refusal on every C-string argument, closed handles, and closing a library while four threads render.

- **Ownership test**: wraps `genui_string_free` and the two handle frees with counters, then checks one string free per returned string (none for a call refused in Python or failed in the library) and one handle free per handle, whether closed twice or collected.
- **Leak test**: 100 warm-up rounds of every call, error paths included, then 2,000 more; peak RSS (`ru_maxrss`) must grow less than 4 MiB. With `genui_string_free` made a no-op it grows about 18 MB and fails, so it catches a leaked string per call, not a few bytes.

## 7. Adding a regression test

| The bug is in | Put the test in |
| --- | --- |
| Lexing, parsing, fences, number formatting, collation, the regex translation | A `#[cfg(test)]` module in that `src/` file. A new regex construct always gets a `rules.rs` case (AGENTS.md section 5) |
| Behaviour the spec defines (render result, errors, merge, streaming) | First check whether upstream OpenUI has a fixture. The vendored fixtures are never edited; add a Rust test that builds the program inline, or get the case into OpenUI and re-vendor (section 9) |
| A hang, crash, recursion or a limit | `tests/limits.rs`, inside `small_stack` if anything recurses, with a time bound if it could hang |
| An input found by `random.rs` | The minimised input in `tests/limits.rs` (if it is about a limit or the stack) with a comment naming the case number, as `set_value_that_contains_its_own_action_terminates` does |
| The prompt text | `tests/prompt.rs` |
| A C entry point's arguments, ownership or error codes | `crates/genui-ffi/tests/surface.rs`; for C compilation or linking, `tests/c/smoke.c` |
| The header vs the exports | Already `abi.rs`; adding a function means the full list in AGENTS.md section 4 |
| JS memory, traps, `Uint8Array` views | `bindings/typescript/test/genui.test.ts` |
| Swift wrapping, `JSONValue` decoding | `bindings/swift/Tests/GenuiTests/GenuiTests.swift` |
| The JNI shim, Kotlin wrapping, `JsonValue` | `bindings/kotlin/src/test/kotlin/io/github/whit3rabbit/genui/GenuiTest.kt` |

A JSON shape change touches Rust, Swift, Kotlin, TypeScript, Python and Go together (AGENTS.md invariant 6); test it in all of them.

## 8. Known gaps

- **An `unchecked` validation case passes.** In `run_case`, any `Validation::Unchecked` in `validation.json` returns `Err`, counted as `PARTIAL`, and the test asserts only on failures. It also discards that case's other diffs. Today it prints `0 partial`; check the `--nocapture` line after touching `rules.rs`.
- Level 2 (`interactions.json`, 12 cases) runs in Rust, Swift and TypeScript. The bindings have no parser API, so their replays find a clicked or typed component from the statement line in `input.oui` (`id = Button("Label"`) instead of the parsed statement; a fixture whose statement does not start that way would not be found. Swift takes the first argument's prop name from `components[type].signature`, since `JSONValue` loses the schema's key order, and walks props in sorted order, so with two equal matches it could pick a different component than Rust (no fixture has two).
- The binding suites compare error codes only, not `statementId` or `errorObjects`.
- `random.rs` seeds only from `input.oui`; streaming and editing fixtures are not mutated, and `merge` always gets the same patch.
- Only four limits tests run on the 2 MiB stack; `deep_nesting_drops_the_statement` runs on the test harness's own thread.
- No test of the TypeScript wrapper marking an instance dead after a `WebAssembly.RuntimeError` (a trap).
- `harness_detects_a_wrong_expectation` does not mutate `state`, `statements` or `errorObjects`.

## 9. Re-vendoring the OpenUI fixtures

Do this as its own change. Steps:

1. Clone `https://github.com/thesysdev/openui` and check out the new commit.
2. Replace `crates/genui-lang/tests/fixtures/1.0/` with that commit's `spec/fixtures/1.0/`, whole (delete removed cases too).
3. Replace `crates/genui-lang/tests/fixtures/prompt/expected-spec.json` and `expected-prompt.txt` with the files from `packages/swift-lang/Tests/SharedFixtureTests/Fixtures/`.
4. Diff `packages/lang-core/src/parser/prompt.ts` between the old and new commit, and port any change to `crates/genui-lang/src/prompt.rs`.
5. Update the full commit hash in `fixtures/NOTICE.md`, the short one in AGENTS.md section 2, and the license text in `NOTICE.md` if upstream's changed.
6. Run everything: `cargo test --locked` (watch `cases, failed, partial` with `--nocapture`), the long random pass, and both bindings. Update the binding READMEs if the count of 49 cases changes.
7. Note in the commit message which new cases needed code changes.

### The Intelligent UI fixtures

`crates/genui-lang/tests/fixtures/intelligent-ui/` (its `NOTICE.md` names the commit) and `docs/libraries/intelligent-ui.json` come from the same upstream commit: replace them together. `src/stdfn/tests.rs` replays the 3,125 recorded calls through whole renders. Calls that differ on purpose are grouped by reason in `DIFFERENT`, and `KNOWN` pins their number, so a new difference inside a group also fails. These files are not in the published crate, so `cargo test` passes only in this repository.

Other tests of this release: `tests/jsx.rs` (a JSX and an OpenUI Lang program must give the same `root`, every prefix of a page, clicks, what is refused, and that the prompt shows only what works), `random_jsx_never_panics_or_hangs` in `tests/random.rs`, `tests/diagnostics.rs` (each kind of dropped text, and `repair_prompt`), `tests/state_defaults.rs` (what a `$state` default may read, Lang 1.1).

## 10. CI and `act`

`.github/workflows/ci.yml` runs on every branch push, pull requests, by hand, and when called by `publish.yml`:

| Job | Runner | Steps |
| --- | --- | --- |
| `test` | ubuntu-22.04 | `cargo fmt --check`, clippy (`--all-targets -D warnings`), `cargo test --locked`, then 100,000 random cases in release |
| `msrv` | ubuntu-22.04 | Rust 1.82, `cargo update -p indexmap --precise 2.7.1`, `cargo test` |
| `typescript` | ubuntu-22.04 | clippy for wasm32 (`src/wasm.rs` compiles only there), Node 22, `npm test`, `tsc` 5.8.3 through `npx` |
| `swift` | macos-15 | `./build-xcframework.sh && swift test` |

**Documentation.** The separate [Pages workflow](../.github/workflows/pages.yml) builds the WebAssembly module and renders the Markdown with Pandoc on Ubuntu 24.04. It runs `node --test site/test.mjs` against the generated files. The tests check documentation URLs in project Markdown, generated pages and search results, render the quickstart and all 50 component examples, and verify state changes in the interactive cards. Pull requests affecting the docs or their inputs run the build and tests. Only `main` can deploy. See [Documentation site](https://whit3rabbit.github.io/genui/testing.html#11-documentation-site) for the local commands and Pages setup.

**MSRV pin.** `rust-version` is 1.82. The committed lock resolves `indexmap` 2.14, which needs 1.85, so the job pins 2.7.1 in its own checkout. It checks genui's code against 1.82, not the lock, and runs without `--locked`. Never commit that pin. AGENTS.md notes that 1.82 uses the old test-binary layout, so a layout bug shows only on stable.

### Run Linux jobs locally

Use Docker and [`act`](https://github.com/nektos/act). This example uses the Colima profile `act` on Apple Silicon.

```bash
export DOCKER_HOST="unix://$HOME/.colima/act/docker.sock"
act workflow_dispatch -j test -W .github/workflows/ci.yml \
  -P ubuntu-22.04=catthehacker/ubuntu:act-22.04 \
  --container-architecture linux/arm64 --container-daemon-socket - --no-cache-server \
  --secret-file /dev/null --env-file /dev/null --var-file /dev/null --input-file /dev/null
```

Repeat with `-j msrv` and `-j typescript`. The `swift` job needs macOS.

### Publish dry run

Run the tag workflow in an isolated `act` environment without release credentials. These commands simulate a tag push. The publish job should stop at the branch or authentication check.

```bash
printf '{"ref":"refs/tags/v0.4.0"}\n' > "${TMPDIR:-/tmp}/genui-tag.json"
act push -e "${TMPDIR:-/tmp}/genui-tag.json" -W .github/workflows/publish.yml \
  -P ubuntu-22.04=catthehacker/ubuntu:act-22.04 \
  --container-architecture linux/arm64 --container-daemon-socket - --no-cache-server \
  --secret-file /dev/null --env-file /dev/null --var-file /dev/null --input-file /dev/null
```

The tag must name the version in `Cargo.toml` or the version check stops first. If the auth step ever gets a token under `act`, stop the run.

## 11. Documentation site

The [documentation site](https://whit3rabbit.github.io/genui/) builds from the Markdown in `docs/`, the guides and examples in [site/](../site/), and the TypeScript binding. To preview it locally, use Node 22.18 or later, Rust, Pandoc 3 and Python 3. On macOS, Homebrew provides Pandoc with `brew install pandoc`.

```bash
rustup target add wasm32-unknown-unknown
sh bindings/typescript/build-wasm.sh
node site/build.mjs
node --test site/test.mjs
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/pages
```

Open `http://127.0.0.1:8000/`. Rerun the Node build after edits. Rebuild WebAssembly after a Rust change.

In **Settings > Pages > Build and deployment**, select **GitHub Actions** as the source. [Documentation](../.github/workflows/pages.yml) builds and tests changes on relevant pull requests. On a push to `main` or a manual run from `main`, it uploads `target/pages` and deploys it to the `github-pages` environment. If you enable Pages after merging, run **Actions > Documentation > Run workflow** on `main`.

## 12. Publishing

`genui-lang` and `genui-ffi` go to crates.io together, with the same version (`[workspace.package]` and the `genui-lang` entry in `[workspace.dependencies]`). `.github/workflows/publish.yml` runs on a `v*` tag:
1. The CI checks.
2. A check that the tag names that version, and that the tagged commit is on `main`.
3. `cargo publish` for each crate. Auth is the `CARGO_REGISTRY_TOKEN` secret when it is set, otherwise [trusted publishing](https://crates.io/docs/trusted-publishing).

A version already on crates.io is skipped, so a failed run can be re-run.

crates.io sets up trusted publishing only for a crate that exists, so the first release uses the stored token:

1. In the GitHub repository, create the `release` environment with a required reviewer and a deployment rule for `v*` tags. Store `CARGO_REGISTRY_TOKEN` (an API token with the `publish-new` and `publish-update` scopes) as a secret of that environment, not of the repository.
2. Tag and push (below). The workflow publishes with the token.
3. On each crate's crates.io settings page, add a trusted publisher: owner `whit3rabbit`, repository `genui`, workflow `publish.yml`, environment `release`.
4. Delete the secret and revoke the token. Later releases use trusted publishing.

After that, a release is:
1. Bump `version` in both places in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, then bump `bindings/typescript/package.json`, `bindings/kotlin/build.gradle.kts` and the versions quoted in `docs/RUST.md`, `docs/KOTLIN.md`, `docs/TESTING.md` and `site/recipes/kotlin.md`.
2. Add the version to [CHANGELOG.md](https://github.com/whit3rabbit/genui/blob/main/CHANGELOG.md).
3. Commit.
4. Push `main`, then `git tag v<version>` and push the tag.
5. After the crates are published, create the GitHub release from the changelog entry.

The Swift and TypeScript packages are not published by this workflow.
