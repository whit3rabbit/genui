# genui documentation

Browse the [documentation site](https://whit3rabbit.github.io/genui/), try [interactive examples](https://whit3rabbit.github.io/genui/components.html), or open the [API reference](https://whit3rabbit.github.io/genui/api.html). The [local preview instructions](TESTING.md#11-documentation-site) build the same site from this checkout.

| Doc | For | What it holds |
| --- | --- | --- |
| [INTEGRATING.md](INTEGRATING.md) | App authors | Adding genui to an app: the decisions (fence or tool, library, prompt, state, actions, errors), a test checklist, and one tested recipe each for Rust, Swift, TypeScript and C |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Contributors | The pipeline from reply text to summary JSON, streaming, state, limits and the evaluation budget, the regex translation, how the C ABI and the bindings sit on the core |
| [API.md](API.md) | Everyone | The library spec, the render result and summary tree, every error code, validation rules, prompt options, the C ABI reference, and how the Rust, Swift, TypeScript and Python APIs map |
| [libraries/](libraries/README.md) | Host authors | OpenUI's Intelligent UI library spec, whose 59 functions genui implements |
| [JSX.md](JSX.md) | Host authors | Pages written as Markdown with JSX tags instead of OpenUI Lang: what is read, what is refused |
| [schema/](schema) | Host authors | JSON Schema (draft 2020-12) for the render result, the validation result, the prompt options, tool calls and dispatches |
| [RUST.md](RUST.md) | Rust and Tauri hosts | Using `genui-lang` directly, custom functions through `Host`, Tauri commands and events |
| [SWIFT.md](SWIFT.md) | Swift hosts | The Swift package, the xcframework, a SwiftUI renderer, Swift 6 concurrency |
| [PYTHON.md](PYTHON.md) | Python hosts | The `ctypes` package, building the shared library, threads and memory |
| [GO.md](GO.md) | Go hosts | The cgo package, building and linking the static library, threads and the thread-local error |
| [KOTLIN.md](KOTLIN.md) | Android and JVM hosts | The Kotlin library, the JNI shim, Android ABIs, running the tests on ART |
| [TYPESCRIPT.md](TYPESCRIPT.md) | JavaScript hosts | The TypeScript wrapper in Node, browsers, workers and bundlers; Content Security Policy |
| [COPILOTKIT.md](COPILOTKIT.md) | CopilotKit apps | genui as a CopilotKit frontend tool: a tested React recipe, the OpenIntelligentUI patch, safety and limits |
| [WASM.md](WASM.md) | Any WebAssembly host | Building the module, its exports, the memory protocol, traps, driving it without the wrapper |
| [TESTING.md](TESTING.md) | Contributors | Every test suite, the conformance harness, random tests, CI and `act`, re-vendoring the fixtures |

Start with the [README](../README.md) for what genui is, and [AGENTS.md](../AGENTS.md) for the rules that hold when changing it.
