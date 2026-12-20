# genui documentation

Browse the [documentation site](https://whit3rabbit.github.io/genui/), start with the [quickstart](https://whit3rabbit.github.io/genui/quickstart.html), try [interactive examples](https://whit3rabbit.github.io/genui/components.html), or open the [API reference](https://whit3rabbit.github.io/genui/api.html). The [local preview instructions](https://whit3rabbit.github.io/genui/testing.html#11-documentation-site) build the same site from this checkout.

| Doc | For | What it holds |
| --- | --- | --- |
| [Integration guide](https://whit3rabbit.github.io/genui/integrating.html) | App authors | Adding genui to an app: the decisions (fence or tool, library, prompt, state, actions, errors), a test checklist, and one tested recipe each for Rust, Swift, TypeScript and C |
| [Architecture](https://whit3rabbit.github.io/genui/architecture.html) | Contributors | The pipeline from reply text to summary JSON, streaming, state, limits and the evaluation budget, the regex translation, how the C ABI and the bindings sit on the core |
| [API reference](https://whit3rabbit.github.io/genui/api.html) | Everyone | The library spec, the render result and summary tree, every error code, validation rules, prompt options, the C ABI reference, and how the Rust, Swift, TypeScript and Python APIs map |
| [Component library](https://whit3rabbit.github.io/genui/library.html) | Host authors | OpenUI's Intelligent UI library spec, whose 59 functions genui implements |
| [JSX pages](https://whit3rabbit.github.io/genui/jsx.html) | Host authors | Pages written as Markdown with JSX tags instead of OpenUI Lang: what is read, what is refused |
| [JSON schemas](https://whit3rabbit.github.io/genui/api.html#json-schemas) | Host authors | JSON Schema (draft 2020-12) for the render result, the validation result, the prompt options, tool calls and dispatches |
| [C and C++](https://whit3rabbit.github.io/genui/c.html) | Native hosts | Headers, linker flags, memory ownership and a first render |
| [Rust](https://whit3rabbit.github.io/genui/rust.html) | Rust and Tauri hosts | Using `genui-lang` directly, custom functions through `Host`, Tauri commands and events |
| [Swift](https://whit3rabbit.github.io/genui/swift.html) | Swift hosts | The Swift package, the xcframework, a SwiftUI renderer, Swift 6 concurrency |
| [Python](https://whit3rabbit.github.io/genui/python.html) | Python hosts | The `ctypes` package, building the shared library, threads and memory |
| [Go](https://whit3rabbit.github.io/genui/go.html) | Go hosts | The cgo package, building and linking the static library, threads and the thread-local error |
| [Kotlin](https://whit3rabbit.github.io/genui/kotlin.html) | Android and JVM hosts | The Kotlin library, the JNI shim, Android ABIs, running the tests on ART |
| [TypeScript](https://whit3rabbit.github.io/genui/typescript.html) | JavaScript hosts | The TypeScript wrapper in Node, browsers, workers and bundlers; Content Security Policy |
| [CopilotKit](https://whit3rabbit.github.io/genui/copilotkit.html) | CopilotKit apps | genui as a CopilotKit frontend tool: a tested React recipe, the OpenIntelligentUI patch, safety and limits |
| [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html) | Any WebAssembly host | Building the module, its exports, the memory protocol, traps, driving it without the wrapper |
| [Testing](https://whit3rabbit.github.io/genui/testing.html) | Contributors | Every test suite, the conformance harness, random tests, CI and `act`, re-vendoring the fixtures |

Start with the [introduction](https://whit3rabbit.github.io/genui/) for what genui is, and [AGENTS.md](../AGENTS.md) for the rules that hold when changing it.
