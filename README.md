# genui

A Rust implementation of [OpenUI Lang 1.0](https://github.com/thesysdev/openui/blob/main/spec/language.md), the compact language a model writes to describe a UI built from your own components. One core with bindings for Rust, C, Swift, and TypeScript (through WebAssembly). Written for a Tauri app (Joan) and a SwiftUI app (TurboSpark).

The model writes a program like this:

```
root = Card("Flights", [list])
list = @Each(flights.rows, "f", FlightCard(f.from, f.to, f.price))
flights = Query("search_flights", {from: $from}, {rows: []})
```

genui parses it as it streams in, checks it against your component library, evaluates it, and returns a JSON tree that the host draws with its own components. The host owns the renderer and every side effect.

## What is here

| Path | What it is | Published |
| --- | --- | --- |
| [`crates/genui-lang`](crates/genui-lang) | Parser, validator, evaluator, edit-mode merge, system prompt generator | crates.io |
| [`crates/genui-ffi`](crates/genui-ffi) | C ABI over `genui-lang` (`include/genui.h`), JSON in and out. Builds as a static library, an `rlib`, and a WebAssembly module | crates.io |
| [`bindings/swift`](bindings/swift) | Swift package over the C ABI (`GenuiFFI.xcframework`), macOS and iOS | Not yet |
| [`bindings/typescript`](bindings/typescript) | TypeScript over the WebAssembly module, for Node and browsers; the JSON types alone for Tauri | Not yet (`private` in `package.json`) |

Pick a binding:

| Host | Use |
| --- | --- |
| Rust, Tauri backend | `genui-lang` directly. A Tauri app sends the JSON to its webview and can type it with `bindings/typescript/src/types.ts`. |
| Swift (SwiftUI, AppKit, UIKit) | `bindings/swift` |
| C, C++, any language with a C FFI | `genui-ffi` and `genui.h` |
| Node, browser, Deno | `bindings/typescript` with `genui_ffi.wasm` |
| A webview whose CSP forbids WebAssembly (Joan) | Call `genui-lang` from Rust. Compiling wasm needs `'wasm-unsafe-eval'`. |

Documentation: [docs/](docs/README.md) (architecture, API and JSON schemas, Rust and Tauri, Swift, TypeScript, WebAssembly, testing).

## Safety model

Model output is untrusted, so the core is built to be boring:

- No I/O, no network, no threads, no `unsafe` outside the C boundary. The WebAssembly module imports nothing at all (a test checks this), so it has no means to reach anything outside its own memory.
- Actions (`@ToAssistant`, `@OpenUrl`, `@Set`, custom actions) come back as data. genui never runs them. `Query` and `Mutation` never fetch: references read their defaults.
- Every input is bounded: 512 KiB of source, 4096 statements, 96 levels of nesting, 200,000 evaluation steps (copying a reused value costs its size), 10,000 array items, 128 levels of evaluation. Most limits give an error entry. Known exceptions are listed under "Known issues" below.
- The `pattern` validation rule uses `regex` (linear time) after translating ECMAScript syntax. A pattern whose meaning could differ from JavaScript's comes back `unchecked`, never valid.

## Quick look

Rust:

```rust
use genui_lang::{Library, NoHost, Stream};

let lib = Library::from_json(&std::fs::read_to_string("library.json")?)?;
let mut stream = Stream::new();
for chunk in model_reply_chunks {
    stream.push(&chunk);
    let frame = stream.render(&lib, &NoHost); // frame.root is the tree to draw
}
let done = stream.finish(&lib, &NoHost);

let spec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("library.json")?)?;
let prompt = genui_lang::system_prompt(&spec, &serde_json::json!({ "bindings": true }))?;
```

Swift:

```swift
import Genui

let lib = try GenuiLibrary(specJSON: libraryJSON)
let stream = try lib.makeStream()
try stream.push(chunk)
let frame = try stream.render()        // frame.root: JSONValue
let done = try stream.finish()
```

TypeScript:

```ts
import { loadGenui } from "genui";

const genui = await loadGenui(await fetch("genui_ffi.wasm").then((r) => r.arrayBuffer()));
const lib = genui.library(librarySpec);
const stream = lib.stream();
stream.push(chunk);
const frame = stream.render();         // frame.root: Json
stream.free();
lib.free();
```

The library file is OpenUI's library spec: `root`, `components` with signatures, `schema.$defs`, and optional `functions` and `actions`. The same file drives validation and the prompt.

## The JSON a render returns

```json
{
  "root": { "type": "Stack", "props": { "children": [
    { "type": "Button", "props": { "label": "Go",
      "action": { "actions": [{ "action": "ToAssistant", "args": ["done"] }] } } }
  ] } },
  "errors": [],
  "unresolved": [],
  "orphans": [],
  "incomplete": false,
  "state": { "$n": 1 }
}
```

A component is `{ type, props }`, an action prop `{ actions: [{ action, args }] }`, a bound prop `{ "$binding": "$name" }`. Errors follow the spec's section 8.3: match on `code`, show nothing from `message` or `hint` (they are written for the model). Full shapes: [`bindings/typescript/src/types.ts`](bindings/typescript/src/types.ts) and [`bindings/swift/Sources/Genui/Types.swift`](bindings/swift/Sources/Genui/Types.swift).

## Conformance

`crates/genui-lang/tests/fixtures/1.0` is OpenUI's conformance suite, vendored with its MIT notice.

| Check | Status |
| --- | --- |
| Level 1 fixtures (parse, render, errors, state, merge, streaming), Rust | 59 of 59 |
| Level 1 program cases through Swift and through WebAssembly | The cases without streaming chunks, a patch, rules, or `@Upper` (46 when the TypeScript suite counts them) |
| Level 2 (`interactions.json`, running actions) | Not run yet |
| System prompt vs lang-core | Byte-identical on swift-lang's shared fixture, from Rust, Swift, and WebAssembly |
| Every prefix of every fixture, streamed | Renders without panicking |
| Random inputs (`tests/random.rs`) | 3000 per test run, 100,000 in CI, 500,000 passed once in release |

## Develop

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
GENUI_RANDOM_CASES=500000 cargo test --release --test random
```

```bash
cd bindings/typescript && npm test             # builds genui_ffi.wasm, runs node --test
cd bindings/swift && ./build-xcframework.sh && swift test
```

Requirements:
- The C test (`genui-ffi/tests/c_smoke.rs`) needs a C compiler (`cc` or `$CC`).
- The TypeScript binding needs the `wasm32-unknown-unknown` Rust target and Node 22.18 or later, which runs `.ts` files directly.
- The Swift package needs Xcode 16 or later, plus the `aarch64-apple-darwin` and `x86_64-apple-darwin` targets. With `aarch64-apple-ios` and `aarch64-apple-ios-sim` installed as well, the xcframework gets iOS slices.

MSRV is 1.82 for genui's own code. The current lock resolves `indexmap` 2.14, which needs 1.85, so the MSRV job pins `indexmap` 2.7.1 before testing.

### CI

`.github/workflows/ci.yml` has four jobs:

| Job | Runs on | What it runs |
| --- | --- | --- |
| `test` | Linux | fmt, clippy, tests, 100,000 random cases |
| `msrv` | Linux | the tests on Rust 1.82 |
| `typescript` | Linux | clippy for wasm32, the TypeScript tests, `tsc` |
| `swift` | macOS | builds the xcframework, then `swift test` |

The Linux jobs run locally with [`act`](https://github.com/nektos/act) and Docker (here a Colima profile; `linux/arm64` is for Apple Silicon):

```bash
export DOCKER_HOST="unix://$HOME/.colima/act/docker.sock"
act workflow_dispatch -j test -W .github/workflows/ci.yml \
  -P ubuntu-22.04=catthehacker/ubuntu:act-22.04 \
  --container-architecture linux/arm64 --container-daemon-socket - --no-cache-server \
  --secret-file /dev/null --env-file /dev/null --var-file /dev/null --input-file /dev/null
```

Repeat with `-j msrv` and `-j typescript`. The `swift` job cannot run under `act`; run its two commands on a Mac instead. So far:
- The three Linux jobs have run on Linux arm64 under `act`.
- The Swift tests have run on macOS.
- Windows, x86_64 Linux and GitHub's own runners have not run.

### Publishing

`genui-lang` and `genui-ffi` go to crates.io together, with the same version (`[workspace.package]` and the `genui-lang` entry in `[workspace.dependencies]`). `.github/workflows/publish.yml` runs on a `v*` tag:
1. The CI checks.
2. A check that the tag names that version.
3. `cargo publish` for each crate, through [trusted publishing](https://crates.io/docs/trusted-publishing), so no token is stored.

A version already on crates.io is skipped, so a failed run can be re-run.

crates.io sets up trusted publishing only for a crate that exists, so the first release is by hand:

1. `cargo publish -p genui-lang`, then `cargo publish -p genui-ffi`, with an API token that has the `publish-new` scope. Revoke the token afterwards.
2. On each crate's crates.io settings page, add a trusted publisher: owner `whit3rabbit`, repository `genui`, workflow `publish.yml`, environment `release`.
3. In the GitHub repository, create the `release` environment with a required reviewer.

After that, a release is:
1. Bump `version` in both places in `Cargo.toml`.
2. Commit.
3. `git tag v<version>` and push the tag.

The Swift and TypeScript packages are not published by this workflow.

Under `act` the publish job stops at the auth step (act has no OIDC token), which makes it safe to run with a `push` event whose `ref` is `refs/tags/v0.1.0`.

## Known issues

Found while writing `docs/` (2026-12-06), confirmed, not fixed yet:

- **Value size is not budgeted.** `+` on strings costs one step whatever the length, and `size_capped` counts a string as one node. A 341-byte reply renders a 16 MiB string; about 30 doublings exhaust memory, which aborts a native host and traps the WebAssembly module.
- **The step budget is per `$state` default.** `Document::initial_state` gives each default its own 200,000 steps, so many expensive defaults multiply the work (200 defaults ran 2 million steps without an error).
- **Silent limits.** Arrays past 10,000 items are cut, and a statement nested past 96 levels is dropped, both without an error entry.
- **`genui_stream_push` after `finish`** counts the finished reply toward the 512 KiB limit before the reset, so a valid new chunk can fail with `GENUI_ERR_LIMIT`.
- **`genui_alloc` promises alignment 1**, but out-parameter slots are written as pointers. Correct in practice (the allocator returns 8-aligned blocks), undefined behaviour in principle.
- **The TypeScript wrapper** does not convert pointers with `>>> 0`, so it would fail once the module's memory passes 2 GiB.

## Not done

- Level 2 conformance (an action runner).
- Host callbacks for custom library functions over the C ABI. Rust hosts implement `Host`. C, Swift and WebAssembly hosts get `null` and a `runtime-error` entry.
- Distribution of the bindings: a prebuilt xcframework zip for Swift Package Manager, and an npm package with the wasm.
- Constrained decoding (`genui-grammar`), planned for TurboSpark.

## License

MIT. The vendored OpenUI fixtures and prompt text are MIT, Thesys Inc. (`crates/genui-lang/tests/fixtures/NOTICE.md`).
