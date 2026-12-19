# genui

[![crates.io](https://img.shields.io/crates/v/genui-lang.svg)](https://crates.io/crates/genui-lang)
[![docs.rs](https://img.shields.io/docsrs/genui-lang)](https://docs.rs/genui-lang)
[![CI](https://github.com/whit3rabbit/genui/actions/workflows/ci.yml/badge.svg)](https://github.com/whit3rabbit/genui/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

genui is a library for generative UI in chat apps: instead of answering only in text, the model answers with cards, lists, forms and buttons, the way ChatGPT and similar assistants draw rich replies inline.

The model writes a short program in [OpenUI Lang 1.1](https://github.com/thesysdev/openui/blob/main/spec/language.md), and genui turns it into a JSON tree that your app draws with its own native components.

The core is Rust, with a C ABI and bindings for Swift and TypeScript (through WebAssembly). It was written for a Tauri app and a SwiftUI app that needed the same parser on both sides.

[Based on](#based-on) • [Install](#install) • [Usage](#usage) • [Safety model](#safety-model) • [Docs](docs/README.md) • [License](#license)

## How it works

The model writes a program like this:

```
root = Card("Flights", [list])
list = @Each(flights.rows, "f", FlightCard(f.from, f.to, f.price))
flights = Query("search_flights", {from: $from}, {rows: []})
```

genui parses it as it streams in, checks it against your component library, evaluates it, and returns a JSON tree of `{ type, props }` nodes ([the shape](#the-json-a-render-returns)). Your app maps each `type` to a real view (a SwiftUI `View`, a React component, anything). genui never draws, never fetches, never calls a tool and never opens a URL. The host owns the renderer and every side effect; genui's runtime tells it which tool calls are due and which events a click produced.

The same library file that drives validation also generates the system prompt that teaches the model your components, so the two cannot drift apart.

## Based on

genui is an independent Rust implementation of OpenUI Lang, the language and spec created by Thesys in [thesysdev/openui](https://github.com/thesysdev/openui) (MIT).

- The language, its semantics and the error codes follow OpenUI's [language spec](https://github.com/thesysdev/openui/blob/main/spec/language.md).
- The system prompt generator is a port of OpenUI's `lang-core` (`packages/lang-core/src/parser/prompt.ts`), and its output is byte-identical on lang-core's shared fixture.
- The conformance fixtures in `crates/genui-lang/tests/fixtures/` are vendored from OpenUI at commit `5d0d1f51`, with their notice in [NOTICE.md](crates/genui-lang/tests/fixtures/NOTICE.md).

genui is not affiliated with Thesys. The crate names `openui` and `openui-lang` belong to other Rust implementations, not this one.

## Install

| Host | Package | Where it comes from |
| --- | --- | --- |
| Rust, Tauri backend | `genui-lang` | crates.io |
| C, C++, anything with a C FFI | `genui-ffi` + `genui.h` | crates.io |
| Swift (SwiftUI, AppKit, UIKit) | `bindings/swift` | Build from a checkout |
| Node, browser, Deno | `bindings/typescript` | Build from a checkout |
| Go (cgo) | `bindings/go` | Build from a checkout ([GO.md](docs/GO.md)) |
| Kotlin (Android, JVM) | `bindings/kotlin` | Build from a checkout ([KOTLIN.md](docs/KOTLIN.md)) |

Only the two Rust crates are published. The Swift package and the npm package are not on a registry yet, so both are built from a clone of this repository.

### Rust

Requires Rust 1.82 or later.

```bash
cargo add genui-lang
cargo add serde_json --features preserve_order
```

`preserve_order` matters: positional arguments map to props by the schema's key order. Cargo unifies features, so it is on for every `serde_json` in your build either way; listing it keeps that visible.

<details>
<summary>Pinned to Rust 1.82?</summary>

genui's own code builds on 1.82, but a fresh lock resolves `indexmap` 2.14, which needs 1.85. Pin it in your own lock:

```bash
cargo update -p indexmap --precise 2.7.1
```

</details>

### Swift

Requires Xcode 16 or later (Swift tools 6.0), macOS 13 or iOS 16, and Rust with the Apple targets. The package wraps a static library that you build once from a checkout.

```bash
git clone https://github.com/whit3rabbit/genui
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cd genui/bindings/swift && ./build-xcframework.sh
```

Then add it as a path dependency. The package identity is the folder name, `swift`, not `Genui`:

```swift
dependencies: [
    .package(path: "../genui/bindings/swift"),
],
targets: [
    .target(name: "App", dependencies: [.product(name: "Genui", package: "swift")]),
]
```

Re-run `build-xcframework.sh` after every update of the checkout. For iOS slices, also add `aarch64-apple-ios` and `aarch64-apple-ios-sim`; they build only when both are installed, and have not been tested yet ([SWIFT.md](docs/SWIFT.md)).

### TypeScript

Requires Node 22.18 or later (it runs the package's `.ts` files directly) or a bundler that compiles TypeScript, plus Rust with the `wasm32-unknown-unknown` target.

```bash
git clone https://github.com/whit3rabbit/genui
rustup target add wasm32-unknown-unknown
cd genui/bindings/typescript && npm run build:wasm
```

Then, in your app:

```bash
npm install ../genui/bindings/typescript
```

`npm install <path>` makes a symlink, which Node needs: it refuses to strip types under `node_modules`. If you type-check with `tsc`, enable `allowImportingTsExtensions` and add `esnext.disposable` to `lib` ([TYPESCRIPT.md](docs/TYPESCRIPT.md)).

## Usage

Every binding takes the same input, an OpenUI library spec: `root`, `components` with signatures, `schema.$defs`, and optional `functions` and `actions`. A complete example is [the fixture library](crates/genui-lang/tests/fixtures/1.0/library.json), and every field is described in [API.md](docs/API.md). To start from a full set of components and functions, take OpenUI's [Intelligent UI library](docs/libraries/README.md).

The loop is the same everywhere. Load the library once, generate the system prompt, then for each model reply push chunks into a stream and draw each frame. [docs/INTEGRATING.md](docs/INTEGRATING.md) walks through adding genui to an app, with a tested recipe for each language.

### Rust

```rust
use genui_lang::{Library, NoHost, Stream};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string("library.json")?;
    let lib = Library::from_json(&text)?;

    // Send this as the system prompt.
    let spec: serde_json::Value = serde_json::from_str(&text)?;
    let prompt = genui_lang::system_prompt(&spec, &serde_json::json!({ "bindings": true }))?;

    // One Stream per model reply.
    let mut stream = Stream::new();
    for chunk in ["root = Stack([Te", "xt(\"Hel", "lo\")])"] {
        stream.push(chunk);
        let frame = stream.render(&lib, &NoHost); // frame.root is the tree to draw
    }
    let done = stream.finish(&lib, &NoHost);
    Ok(())
}
```

For a Tauri app, run this in the backend and emit the JSON to the webview, typed there with `bindings/typescript/src/types.ts` ([RUST.md](docs/RUST.md)).

### Swift

```swift
import Genui

let lib = try GenuiLibrary(specJSON: libraryJSON)        // share across threads
let system = try lib.prompt(optionsJSON: #"{"bindings": true}"#)

let stream = try lib.makeStream()                         // one task at a time
for try await chunk in reply {
    try stream.push(chunk)
    draw(try stream.render().root)                        // root: JSONValue
}
let done = try stream.finish()
```

### TypeScript

```ts
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { loadGenui } from "genui";

const require = createRequire(import.meta.url);
const genui = await loadGenui(await readFile(require.resolve("genui/genui_ffi.wasm")));

const lib = genui.library(librarySpec);                  // object or JSON text
const system = lib.prompt({ bindings: true });
const stream = lib.stream();
try {
  for await (const chunk of reply) {
    stream.push(chunk);
    draw(stream.render().root);                          // root: Json
  }
  const done = stream.finish();
} finally {
  stream.free();
  lib.free();
}
```

In a browser, fetch or `compileStreaming` the `.wasm` file instead, ideally inside a Web Worker. Compiling WebAssembly needs `'wasm-unsafe-eval'` in the page's CSP. Where the CSP forbids it, parse on the server and send the JSON ([TYPESCRIPT.md](docs/TYPESCRIPT.md)).

### The JSON a render returns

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
  "state": { "$n": 1 },
  "diagnostics": []
}
```

A component is `{ type, props }`, an action prop `{ actions: [{ action, args }] }`, a bound prop `{ "$binding": "$name" }`. Errors follow the spec's section 8.3. Match on `code`, and show nothing from `message` or `hint` to the user: they are written for the model. `diagnostics` lists text the parser dropped or cut without an error: `(1 + 2)^3` renders 3, because the language has no `^`. An entry with severity `error` means the page may show a wrong value. `repairPrompt` writes the message that asks the model to fix it, and `merge` applies the answer. Full shapes are in [`types.ts`](bindings/typescript/src/types.ts) and [`Types.swift`](bindings/swift/Sources/Genui/Types.swift).

## Safety model

Model output is untrusted, so the core is built to be boring:

- No I/O, no network, no threads, no `unsafe` outside the C boundary. The WebAssembly module imports nothing at all (a test checks this), so it has no means to reach anything outside its own memory.
- Actions come back as data in the render. The runtime (`dispatch`) runs a click's steps against genui's own state (`@Set`, `@Reset`) and returns host effects (`@ToAssistant`, `@OpenUrl`, custom actions) as events. `Query` and `Mutation` never fetch: genui lists the tool calls that are due, the host makes them and hands the results back, and until then references read their defaults.
- Every input is bounded: 512 KiB of source, 4096 statements, 96 levels of nesting, 512 operators in one chain, 200,000 evaluation steps (copying a reused value costs its size, a string one step per 64 bytes), 10,000 array items, 1 MiB per string, 128 levels of evaluation. Every limit gives an error entry. All `$state` defaults of a reply share one budget.
- The `pattern` validation rule uses `regex` (linear time) after translating ECMAScript syntax. A pattern whose meaning could differ from JavaScript's comes back `unchecked`, never valid.

The step budget counts work, not time. The WebAssembly build is many times slower than native, so a browser host that needs a time limit should run genui in a Worker it can terminate ([WASM.md](docs/WASM.md)).

## What is in the repository

| Path | What it is |
| --- | --- |
| [`crates/genui-lang`](crates/genui-lang) | Parser, validator, evaluator, edit-mode merge, system prompt generator |
| [`crates/genui-ffi`](crates/genui-ffi) | C ABI over `genui-lang` ([`genui.h`](crates/genui-ffi/include/genui.h)), JSON in and out. Builds as a static library, an `rlib`, and a WebAssembly module |
| [`bindings/swift`](bindings/swift) | Swift package over the C ABI (`GenuiFFI.xcframework`), macOS and iOS |
| [`bindings/typescript`](bindings/typescript) | TypeScript over the WebAssembly module, for Node and browsers; the JSON types alone for Tauri; a [CopilotKit](docs/COPILOTKIT.md) adapter |
| [`bindings/python`](bindings/python) | Python over the C ABI with `ctypes` (standard library only), loading `genui-ffi` built as a shared library |
| [`bindings/go`](bindings/go) | Go package over the C ABI with cgo, linking `libgenui_ffi.a`; standard library only |
| [`bindings/kotlin`](bindings/kotlin) | Kotlin over the C ABI through JNI ([`crates/genui-jni`](crates/genui-jni)), Android and the JVM |
| [`docs/libraries`](docs/libraries/README.md) | OpenUI's Intelligent UI library spec: 50 components, and 59 functions genui implements |
| [`docs/JSX.md`](docs/JSX.md) | The second input format: Markdown with JSX tags, in the style of ChatGPT's Intelligent UI (unofficial) |
| [`docs/`](docs/README.md) | Architecture, API and JSON schemas, Rust and Tauri, Swift, TypeScript, Python, Go, Kotlin, WebAssembly, testing |

## Conformance

`crates/genui-lang/tests/fixtures/1.0` is OpenUI's conformance suite.

| Check | Status |
| --- | --- |
| Level 1 fixtures (parse, render, errors, state, merge, streaming), Rust | 59 of 59 |
| Level 1 program cases through Swift, WebAssembly and Python | The cases without streaming chunks, a patch or rules (49 when the TypeScript and Python suites count them) |
| Level 2 (`interactions.json`, running actions), Rust, Swift and WebAssembly | 12 of 12 in each, with test renderers for `Form`, `Input` and `Button` |
| System prompt vs lang-core | Byte-identical on swift-lang's shared fixture, from Rust, Swift, and WebAssembly |
| Every prefix of every fixture, streamed | Renders without panicking |
| Intelligent UI functions, 3,125 calls recorded upstream | 2,762 equal, 363 different on purpose, each group with its reason in `stdfn/tests.rs` |
| Intelligent UI examples | 63 of 66 render clean; the other 3 use values their own spec excludes |
| JSX pages against the same page in OpenUI Lang | Same tree for every pair in `tests/jsx.rs`. ChatGPT's own format is unpublished, so nothing can certify this |
| Random inputs (`tests/random.rs`) | 3000 per test run, 100,000 in CI, 500,000 passed once in release |

Level 2 runs in Rust, Swift and TypeScript. The binding replays locate components from the statement text in `input.oui`, since the bindings have no parser API (docs/TESTING.md section 8).

## Not done

- Host callbacks for functions of your own over the C ABI. Every binding runs the 59 functions of the Intelligent UI library; for any other, Rust hosts implement `Host`, and the rest get `null` and a `runtime-error` entry.
- Distribution of the bindings: a prebuilt xcframework zip for Swift Package Manager, and an npm package with the wasm.
- Constrained decoding (`genui-grammar`).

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
cd bindings/go && ./build.sh && go test -count=1 -race ./...
cd bindings/kotlin && gradle test                # builds libgenui_jni, runs JUnit
```

The C test (`genui-ffi/tests/c_smoke.rs`) also needs a C compiler (`cc` or `$CC`). Rules for changing the code are in [AGENTS.md](AGENTS.md), and every test suite is described in [TESTING.md](docs/TESTING.md).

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
2. A check that the tag names that version, and that the tagged commit is on `main`.
3. `cargo publish` for each crate. Auth is the `CARGO_REGISTRY_TOKEN` secret when it is set, otherwise [trusted publishing](https://crates.io/docs/trusted-publishing).

A version already on crates.io is skipped, so a failed run can be re-run.

crates.io sets up trusted publishing only for a crate that exists, so the first release uses the stored token:

1. In the GitHub repository, create the `release` environment with a required reviewer and a deployment rule for `v*` tags. Store `CARGO_REGISTRY_TOKEN` (an API token with the `publish-new` and `publish-update` scopes) as a secret of that environment, not of the repository.
2. Tag and push (below). The workflow publishes with the token.
3. On each crate's crates.io settings page, add a trusted publisher: owner `whit3rabbit`, repository `genui`, workflow `publish.yml`, environment `release`.
4. Delete the secret and revoke the token. Later releases use trusted publishing.

After that, a release is:
1. Bump `version` in both places in `Cargo.toml`.
2. Commit.
3. Push `main`, then `git tag v<version>` and push the tag.

The Swift and TypeScript packages are not published by this workflow. Under `act` (with `--secret-file /dev/null`) the publish job stops at the main check or the auth step (act has no OIDC token), which makes it safe to run with a `push` event whose `ref` is `refs/tags/v0.3.0`.

## License

MIT, see [LICENSE](LICENSE). The vendored OpenUI fixtures and prompt text are MIT, Thesys Inc. ([NOTICE.md](crates/genui-lang/tests/fixtures/NOTICE.md)).
