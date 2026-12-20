# genui-lang

[OpenUI Lang 1.1](https://github.com/thesysdev/openui/blob/main/spec/language.md) for Rust: parse a model's reply as it streams in, check it against your component library, evaluate it, and get a JSON summary tree to draw with your own components. Also generates the system prompt for the library and applies edit-mode patches.

```rust
use genui_lang::{Library, NoHost, Stream};

let lib = Library::from_json(&library_json)?;
let mut stream = Stream::new();
stream.push("root = Card(\"Hel");
let frame = stream.render(&lib, &NoHost);     // frame.root["props"]["title"] == "Hel"
stream.push("lo\")");
let done = stream.finish(&lib, &NoHost);      // equals a one-shot render of the whole text

let prompt = genui_lang::system_prompt(&library_value, &serde_json::json!({ "bindings": true }))?;
let merged = genui_lang::merge(&current, &patch);
```

- **Nothing runs.** Actions (`@ToAssistant`, `@OpenUrl`, `@Set`, custom ones) come back as steps for the host to run or refuse. `Query` and `Mutation` never fetch: their references read their defaults until the host supplies a tool result.
- **No I/O, no threads, `#![forbid(unsafe_code)]`.**
- **Bounded.** 512 KiB of source, 4096 statements, nesting depth, 200,000 evaluation steps, 10,000 array items, 128 levels of evaluation. A limit gives an error entry, never a hang.
- **`pattern` rules** run on the `regex` crate (linear time) after an ECMAScript translation. A pattern that could mean something else in JavaScript is `Validation::Unchecked`, never valid.
- **Functions:** `StdHost` has the 59 of OpenUI's Intelligent UI library. Implement `Host::call_function` for your own; `NoHost` has none.

Passes all 59 level 1 cases of OpenUI's conformance suite. The prompt is byte-identical to OpenUI lang-core's on its shared fixture.

See the [Rust guide](https://whit3rabbit.github.io/genui/rust.html), the [API reference](https://whit3rabbit.github.io/genui/api.html) and the [language bindings](https://whit3rabbit.github.io/genui/#language-bindings). [`genui-ffi`](https://crates.io/crates/genui-ffi) provides the C ABI.

MSRV 1.82. MIT.
