# genui for Swift hosts

The Swift package in [`bindings/swift`](../bindings/swift) wraps genui's C ABI ([`crates/genui-ffi/include/genui.h`](../crates/genui-ffi/include/genui.h)) for SwiftUI, AppKit and UIKit apps. This guide covers getting it into an app, the API, a SwiftUI renderer with Swift 6 concurrency, and the rules the C library imposes.

Related: [API reference](https://whit3rabbit.github.io/genui/api.html) for the JSON shapes and error codes, [Architecture](https://whit3rabbit.github.io/genui/architecture.html) for how the C ABI and bindings sit on the core, [Testing](https://whit3rabbit.github.io/genui/testing.html) for every test suite.

## 1. Package layout

| Path | What |
| --- | --- |
| `bindings/swift/Package.swift` | Tools version 6.0, platforms macOS 13 and iOS 16. Product `Genui`; targets `CGenui` (binary), `Genui`, `GenuiTests` |
| `bindings/swift/build-xcframework.sh` | Builds `GenuiFFI.xcframework`: static `libgenui_ffi.a`, `genui.h`, and a module map naming the module `CGenui` |
| `bindings/swift/Sources/Genui/Genui.swift` | `GenuiError`, `Genui` (merge, validate, ABI version), `GenuiLibrary`, `GenuiStream` |
| `bindings/swift/Sources/Genui/Types.swift` | `JSONValue`, `ActionStep`, `LangError`, `Diagnostic`, `RenderResult`, `ValidationResult`, `ToolCall`, `ToolCalls`, `Dispatch`, `HostEvent` |
| `bindings/swift/Tests/GenuiTests/GenuiTests.swift` | Swift Testing suite (section 8) |

The xcframework is built from the checkout and is not committed. The package has no Swift dependencies.

## 2. Getting the package into an app

### Local path dependency (what works today)

Build the xcframework first. Without it, SwiftPM stops with `local binary target 'CGenui' ... does not contain a binary artifact`.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cd bindings/swift && ./build-xcframework.sh
```

The script builds `genui-ffi` in release for both macOS targets, merges them with `lipo`, and runs `xcodebuild -create-xcframework`. It deletes the old xcframework before building, so a build of a dependent package that runs at the same moment fails with the error above. Run it again after every genui update: the archive must match the `genui.h` it ships with.

Then, in your `Package.swift`:

```swift
dependencies: [
    .package(path: "../genui/bindings/swift"),
],
targets: [
    .target(name: "App", dependencies: [.product(name: "Genui", package: "swift")]),
]
```

The package identity of a path dependency is the last folder name, here `swift`, not the manifest's `name: "Genui"`. `package: "Genui"` does not resolve.

In an Xcode app project, add the folder with File > Add Package Dependencies > Add Local, then add the `Genui` library to the app target. This route was not tried for this guide; the SwiftPM route above was.

### Release zip (planned, not done)

The plan in `Package.swift` and `bindings/swift/README.md` is to publish the xcframework as a zip on a release and switch the binary target to a URL. The steps, checked locally on the macOS-only xcframework:

```bash
cd bindings/swift && ./build-xcframework.sh
ditto -c -k --keepParent GenuiFFI.xcframework GenuiFFI.xcframework.zip
swift package compute-checksum GenuiFFI.xcframework.zip   # prints a SHA-256 hex string
```

Leave out `--sequesterRsrc`: with it `ditto` adds a `__MACOSX/` folder to the zip. The zip must hold `GenuiFFI.xcframework/` at its root. Then:

```swift
.binaryTarget(
    name: "CGenui",
    url: "https://github.com/<owner>/genui/releases/download/v<version>/GenuiFFI.xcframework.zip",
    checksum: "<output of compute-checksum>"
),
```

Size for reference: the macOS universal archive was 48 MB unpacked and 15 MB zipped (release, unstripped).

### iOS slices

`build-xcframework.sh` adds iOS slices only when both `aarch64-apple-ios` (devices) and `aarch64-apple-ios-sim` (Apple Silicon simulator) are installed:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
```

There is no `x86_64-apple-ios` slice, so an Intel-Mac simulator is not covered. Neither iOS slice has been built or tested yet, here or in CI (the CI `swift` job installs only the two macOS targets).

### A Rust host that already ships a static library

An app that links its own Rust static library should not also link `GenuiFFI.xcframework`: that is two Rust runtimes and two copies of the standard library in one binary. `genui-ffi` builds as an `rlib` too ([`crates/genui-ffi/Cargo.toml`](../crates/genui-ffi/Cargo.toml), `crate-type = ["staticlib", "rlib"]`), so the host can depend on it and re-export it:

```toml
# host's Cargo.toml
[dependencies]
genui-ffi = "<version>"
```

```rust
// host's lib.rs: the re-export is what links genui's #[no_mangle] symbols into this library
pub use genui_ffi;
```

Checked on a scratch `staticlib` crate: with the `pub use`, `nm` lists all the `genui_*` functions in the archive; without it, none (an unused dependency is not linked). Ship `genui.h` with the host's own header. The Swift wrapper's sources import a module named `CGenui`, so to reuse them, copy `Sources/Genui/*.swift` into the host and provide a `CGenui` module map over `genui.h` backed by the host's library. That combination has not been tried.

## 3. The API

All of it is in `Sources/Genui/Genui.swift` and `Types.swift`.

### `Genui` (no library needed)

| Member | Does |
| --- | --- |
| `expectedABIVersion: UInt32` | `GENUI_ABI_VERSION` from the header the wrapper was compiled with |
| `abiVersion: UInt32` | What the linked library reports. Compare the two once at startup; they differ only if the archive and header come from different builds |
| `merge(current:patch:) throws -> String` | Edit mode: applies a patch program to the current one. Over 512 KiB either side throws `.limit` |
| `validate(valueJSON:rulesJSON:) throws -> ValidationResult` | Checks a field value (JSON text) against rules (JSON text) |

`ValidationResult` is `.valid`, `.invalid(rule:)` or `.unchecked(rule:)`. Treat `.unchecked` as not valid: it means a `pattern` could match differently from JavaScript. An unknown result string from a newer C library also maps to `.unchecked`.

### `GenuiLibrary`

`final class GenuiLibrary: @unchecked Sendable`. Immutable after `init`, so one instance can serve every thread and task (`genui.h` contract, rule 4).

| Member | Does |
| --- | --- |
| `init(specJSON:) throws` | OpenUI's library spec. Throws `.json` for bad JSON, `.library` for a rejected spec |
| `prompt(optionsJSON:) throws -> String` | The system prompt, byte-identical to lang-core's without `fence` or `builtinActions`. Options are JSON text (`tools`, `toolCalls`, `bindings`, ...; full list in the [API reference](https://whit3rabbit.github.io/genui/api.html)) |
| `render(_:isFinal:) throws -> RenderResult` | Renders a whole reply at once. `isFinal: false` for text still streaming |
| `renderJSON(_:isFinal:) throws -> String` | The same, as the C library's JSON text, for a host that decodes it itself |
| `repairPrompt(_:) throws -> String?` | The message that asks the model to fix a finished reply, or `nil` when there is nothing to fix |
| `makeStream() throws -> GenuiStream` | A stream for one reply |

Pass spec and options as the text you have. Do not round-trip them through `JSONSerialization` or `JSONValue`: both lose key order, and the prompt prints schemas in key order (`AGENTS.md`, section 5).

### `GenuiStream`

`final class GenuiStream`, deliberately not `Sendable`: one thread or task at a time.

| Member | Does |
| --- | --- |
| `push(_ text: String)` / `push(bytes: [UInt8])` | Appends. A multi-byte character may be split across `push(bytes:)` calls |
| `render() -> RenderResult` | Renders what was pushed so far (not final) |
| `finish() -> RenderResult` | Renders final. Throws `.invalidArgument` if the bytes end inside a UTF-8 sequence |
| `setState(_ name: String, valueJSON: String)` | User input. `name` is `$` plus ASCII letters, digits or `_` (`"$sel"`); anything else throws `.invalidArgument`. `valueJSON` is any JSON text (`"\"b\""`, `"42"`); bad JSON throws `.json` |
| `setEnv(now: Date = Date(), timeZone: TimeZone = .current, seed: UInt64 = random)`, `setEnv(json:)` | The clock, zone and seed for `@Today`, `@FormatDate`, `@Random` and the other [built-in functions](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions). Call it once per stream, and again when the day changes |
| `toolCalls() -> ToolCalls` | After `finish`: the queries due now, each returned once, and every query's fetch state |
| `toolResult(id:resultJSON:)`, `toolError(id:message:)` `-> Dispatch` | Answers a tool call. A mutation's answer resumes or stops the action that ran it |
| `dispatch(pointer:form:label:) -> Dispatch` | A click on the action at `pointer` in the last render's `root` |
| `invalidate(_:)` | Fetch that query again on the next `toolCalls` |
| `setField(form:name:valueJSON:componentType:)` | A form field the user changed; it arrives in each event's `formState` |

Behaviour, checked against `crates/genui-lang/src/lib.rs` and by running it:
- Each render re-parses the whole reply, so the finished result equals `library.render(text)`.
- Values set with `setState` survive re-parses; the program's defaults never overwrite them.
- A `push` after `finish` starts a new reply and clears all state, the user's included.
- After `finish`, call `finish()` again to re-render with new state. `render()` would treat the finished reply as still streaming.

### Results

`RenderResult` (`Codable`, `Sendable`, `Hashable`): `root: JSONValue` (`.null` when nothing renders yet), `errors: [LangError]`, `unresolved`, `orphans`, `incomplete`, `state: [String: JSONValue]`, `diagnostics: [Diagnostic]`. An `"error"` diagnostic means the parser cut or dropped something: `lib.repairPrompt(_:)` gives the message that asks the model to fix it. Shapes and error codes: [API reference](https://whit3rabbit.github.io/genui/api.html).

`LangError` has `source`, `code`, `statementId?`, `component?`, `path?`, `message`, `hint?`, `severity?`. Match on `code`. `message` and `hint` are written for the model: do not show them to users.

`JSONValue` is `.null`, `.bool`, `.number(Double)`, `.string`, `.array`, `.object([String: JSONValue])`, with a `subscript(key:)` for objects and three accessors:

| Accessor | Matches | Returns |
| --- | --- | --- |
| `component` | `{"type": String, "props": {...}}` | `(type: String, props: [String: JSONValue])?` |
| `actionSteps` | `{"actions": [...]}` | `[ActionStep]?`; steps without a string `action` are dropped, missing `args` become `[]` |
| `binding` | `{"$binding": String}` | the state name, `"$q"` |

The summary format has no type tag, so these go by shape. Model-written data such as `{"type": "x", "props": {}}` inside a `Table` cell matches `component` too. Call them on positions where the library's schema expects a component, an action or a binding (for example `Button`'s `action` prop), not on arbitrary values.

`ActionStep` is `action` (the name without `@`: `ToAssistant`, `OpenUrl`, `Set`, `Reset`, `Run`, or a custom action) and `args: [JSONValue]`. The argument shapes, from `summarize_step` in `crates/genui-lang/src/eval.rs`:

| Step | `args` |
| --- | --- |
| `ToAssistant` | `[message]` or `[message, context]` |
| `OpenUrl` | `[url]` |
| `Set` | `["$name", value]`, the value already evaluated |
| `Reset` | `["$a", "$b", ...]` |
| `Run` | `["statementName"]` (a `Query` or `Mutation`) |
| custom | the action's parameters in the library's declared order |

`JSONValue` caveats:
- Numbers are `Double`. An integer above 2^53 loses precision (`9007199254740993` decodes as `9007199254740992`), as in JavaScript.
- `.object` is a Swift `Dictionary`, so key order is lost. Re-encoding a value with `JSONEncoder` gives keys in another order.
- Booleans stay booleans: JSON `1` decodes as `.number(1)`, not `.bool(true)` (checked).

## 4. A SwiftUI renderer

Three files: an actor that owns the stream, a main-actor model that publishes frames and runs actions, and a recursive view. They compile without warnings in Swift 6 language mode (`swift-tools-version: 6.0`, macOS 14, `swift build`), and a scripted run streamed a reply in 7-character chunks, then ran `Set`, `Reset` and `ToAssistant` steps and a state write with the expected results. The component names come from the conformance fixture library, [`crates/genui-lang/tests/fixtures/1.0/library.json`](../crates/genui-lang/tests/fixtures/1.0/library.json). `@Observable` needs macOS 14 or iOS 17; on older systems use `ObservableObject` and `@Published`.

### The stream's owner

`GenuiStream` is not `Sendable`, so it cannot be captured by a `Task` or passed between isolation domains. An actor owns it instead: the actor runs one call at a time (the stream's rule), and only `Sendable` values (`String`, `RenderResult`, `JSONValue`) cross its boundary. Parsing runs off the main actor.

```swift
import Foundation
import Genui

/// Owns one reply's GenuiStream. The actor runs one call at a time, which is the stream's
/// rule, and every Genui call inside a method is synchronous, so the C library's
/// thread-local error is read on the thread that set it.
actor ReplyRenderer {
    private let library: GenuiLibrary
    private let stream: GenuiStream
    /// The whole reply, kept for @Reset (see `reset`).
    private var text = ""
    private var finished = false
    private var lastFrame: ContinuousClock.Instant?

    init(library: GenuiLibrary) throws {
        self.library = library
        self.stream = try library.makeStream()
    }

    /// Appends a chunk. Returns a frame at most once per `interval`: each render re-parses
    /// the whole reply, so rendering on every token costs quadratic time.
    func push(_ chunk: String, interval: Duration = .milliseconds(50)) throws -> RenderResult? {
        try stream.push(chunk)
        text += chunk
        let now = ContinuousClock.now
        if let last = lastFrame, now - last < interval { return nil }
        lastFrame = now
        return try stream.render()
    }

    func finish() throws -> RenderResult {
        finished = true
        return try stream.finish()
    }

    /// @Set and user input. The value is re-encoded as JSON text for the C library.
    func set(_ name: String, to value: JSONValue) throws -> RenderResult {
        try stream.setState(name, valueJSON: Self.json(value))
        return try rerender()
    }

    /// @Reset. The C ABI has no reset call, so the declared defaults are read from a
    /// one-shot render of the same text (no user state) and written back as user state.
    func reset(_ names: [String]) throws -> RenderResult {
        let defaults = try library.render(text, isFinal: finished).state
        for name in names {
            try stream.setState(name, valueJSON: Self.json(defaults[name] ?? .null))
        }
        return try rerender()
    }

    /// After `finish`, `render()` would treat the reply as still streaming; `finish()`
    /// again renders it final with the new state and keeps the user's values.
    private func rerender() throws -> RenderResult {
        finished ? try stream.finish() : try stream.render()
    }

    private static func json(_ value: JSONValue) throws -> String {
        String(decoding: try JSONEncoder().encode(value), as: UTF8.self)
    }
}
```

One `ReplyRenderer` per reply. Share the `GenuiLibrary` across all of them.

### The model: frames and actions

```swift
import Foundation
import Genui
import Observation
import SwiftUI

@MainActor
@Observable
final class ReplyModel {
    private(set) var frame: RenderResult?
    /// Text a ToAssistant step put in the composer. The user still sends it.
    var composer = ""
    private(set) var failure: GenuiError?
    private let renderer: ReplyRenderer

    init(library: GenuiLibrary) throws {
        renderer = try ReplyRenderer(library: library)
    }

    /// Feeds a streamed reply. Rendering happens on the actor, publishing here.
    func consume(_ chunks: AsyncThrowingStream<String, Error>) async {
        do {
            for try await chunk in chunks {
                if let next = try await renderer.push(chunk) { frame = next }
            }
            frame = try await renderer.finish()
        } catch let error as GenuiError {
            failure = error          // .limit: the reply passed 512 KiB
        } catch {
            // The transport failed; keep the last frame.
        }
    }

    func setState(_ name: String, _ value: JSONValue) async {
        do { frame = try await renderer.set(name, to: value) } catch let e as GenuiError { failure = e } catch {}
    }

    /// Runs the steps of one tapped action. Every step is data from the model: each kind
    /// is allowed here on purpose, and anything else is refused.
    func perform(_ steps: [ActionStep], openURL: OpenURLAction) async {
        for step in steps {
            switch step.action {
            case "ToAssistant":
                // args: [message, context?]
                if case .string(let message)? = step.args.first { composer = message }
            case "OpenUrl":
                guard case .string(let s)? = step.args.first, let url = URL(string: s),
                      url.scheme?.lowercased() == "https" else { continue }
                openURL(url)
            case "Set":
                // args: ["$name", value], the value already evaluated
                guard step.args.count == 2, case .string(let name) = step.args[0] else { continue }
                await setState(name, step.args[1])
            case "Reset":
                let names = step.args.compactMap { arg -> String? in
                    if case .string(let n) = arg { return n } else { return nil }
                }
                do { frame = try await renderer.reset(names) } catch let e as GenuiError { failure = e } catch {}
            default:
                // Run (Query or Mutation) and custom actions: not handled by this host.
                continue
            }
        }
    }
}
```

The action rules this shows:
- **Nothing runs without a tap.** `perform` is called only from a button's action, never while rendering.
- **`ToAssistant` fills the composer**; the user decides whether to send it. Sending it automatically lets a reply talk to the model on the user's behalf.
- **`OpenUrl` opens `https` only.** Every other scheme (`http`, `file`, `javascript`, custom app schemes) is dropped. A host that wants more care can show the host name and ask first.
- **`Set` and `Reset` change only genui state** and re-render.
- **`Run` and custom actions are refused here.** genui never fetches a `Query` or `Mutation`; wiring them to tools is the host's decision. `GenuiStream.dispatch(pointer:form:label:)` runs a click's steps in genui and returns the tool calls and events for the host to act on ([runtime reference](https://whit3rabbit.github.io/genui/api.html#61-the-runtime)).

### The view

```swift
import Genui
import SwiftUI

/// The reply: draws the summary tree, never error messages (they are written for the model).
struct ReplyView: View {
    let model: ReplyModel

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let frame = model.frame {
                NodeView(node: frame.root, state: frame.state, model: model)
                if frame.incomplete { ProgressView().controlSize(.small) }
            }
            if model.failure != nil { Text("This reply could not be shown.").foregroundStyle(.secondary) }
        }
    }
}

/// One node of the summary tree, mapped by component type (crates/genui-lang/tests/fixtures/1.0/library.json).
struct NodeView: View {
    let node: JSONValue
    let state: [String: JSONValue]
    let model: ReplyModel
    @Environment(\.openURL) private var openURL

    var body: some View {
        if let (type, props) = node.component {
            switch type {
            case "Stack":
                if props["direction"] == .string("row") {
                    HStack(alignment: .top, spacing: 8) { children(props["children"]) }
                } else {
                    VStack(alignment: .leading, spacing: 8) { children(props["children"]) }
                }
            case "Card":
                GroupBox(string(props["title"])) {
                    VStack(alignment: .leading, spacing: 8) { children(props["children"]) }
                }
            case "Text":
                Text(string(props["text"]))
                    .font(props["variant"] == .string("heading") ? .headline : .body)
            case "Button":
                Button(string(props["label"])) {
                    guard let steps = props["action"]?.actionSteps else { return }
                    Task { await model.perform(steps, openURL: openURL) }
                }
                .disabled(props["action"]?.actionSteps == nil)
            case "Input":
                InputView(name: props["value"]?.binding,
                          placeholder: string(props["placeholder"]),
                          initial: props["value"]?.binding.flatMap { state[$0] }.map(string) ?? "",
                          model: model)
            default:
                Text("[\(type)]").foregroundStyle(.secondary)   // a component this host does not draw
            }
        } else if case .string(let s) = node {
            Text(s)
        }
        // .null (nothing renders yet) and other values draw nothing.
    }

    @ViewBuilder
    private func children(_ value: JSONValue?) -> some View {
        if case .array(let items)? = value {
            // Offsets, not values, as ids: two identical children are legal.
            ForEach(Array(items.enumerated()), id: \.offset) { _, child in
                NodeView(node: child, state: state, model: model)
            }
        }
    }
}

/// A text field bound to `$name`. It keeps its own text and writes state on submit, so a
/// render that arrives mid-typing does not overwrite what the user types.
struct InputView: View {
    let name: String?
    let placeholder: String
    let initial: String
    let model: ReplyModel
    @State private var text: String?

    var body: some View {
        TextField(placeholder, text: Binding(get: { text ?? initial }, set: { text = $0 }))
            .onSubmit {
                guard let name, let text else { return }
                Task { await model.setState(name, .string(text)) }
            }
    }
}

private func string(_ value: JSONValue?) -> String {
    switch value {
    case .string(let s)?: return s
    case .number(let n)?: return n.rounded() == n && abs(n) < 1e15 ? String(Int64(n)) : String(n)
    case .bool(let b)?: return b ? "true" : "false"
    default: return ""
    }
}
```

Notes on the view:
- A bound prop arrives as `{"$binding": "$q"}`. Its current value is in `frame.state["$q"]`, not in the prop.
- `InputView` writes state on submit, not per keystroke. Writes from separate `Task`s are not guaranteed to reach the actor in order, so per-keystroke writes could land out of order.
- Children are identified by position. The tree is rebuilt on every frame, so there is no stable id to use; SwiftUI keeps position-matched views.
- Unknown component types show a placeholder. A real host maps every component of its own library.

Starting a reply:

```swift
let model = try ReplyModel(library: library)
Task { await model.consume(chunks) }   // chunks: AsyncThrowingStream<String, Error>
```

## 5. Threading and the thread-local error

The C contract (`genui.h`, rules 1 and 4):
- After a non-zero return, `genui_last_error()` on the same thread holds the message, until the next call on that thread.
- A library handle may be shared by any threads. A stream is used by one thread at a time.
- Nothing in the library starts a thread or does I/O.

So every wrapper method is synchronous. Inside one method, the C call and the error read (`check` in `Genui.swift`) run with no `await` between them, so they stay on one thread even when called from async code. A suspension there could resume on another thread and read another call's error, or none.

For hosts:
- Call the wrapper from any context; it does not block for I/O, but a render of a large reply is CPU work, so keep it off the main actor (section 4).
- `GenuiLibrary` is `@unchecked Sendable`: the C side guarantees it is immutable. `GenuiStream` is not `Sendable`: own it in an actor, or in one task that does all of its work.
- If you call `CGenui` directly, keep each call and its `genui_last_error` read together with no `await` in between.

## 6. Memory

- Handles are freed in `deinit` (`genui_library_free`, `genui_stream_free`).
- Every returned C string is copied into a Swift `String` and freed with `genui_string_free` before the method returns. Nothing points into library state.
- A stream keeps its library alive on the C side (an `Arc` in `crates/genui-ffi/src/lib.rs`), so releasing the `GenuiLibrary` while a stream is open is safe (test `streamOutlivesItsLibrary`).
- A stream holds the whole reply (up to 512 KiB) plus its state until it is released or a new reply starts.

## 7. Errors and limits

`GenuiError` has `code` and `message`:

| `code` | C value | When |
| --- | --- | --- |
| `.invalidArgument` | 1 | A NUL in a string argument, text that is not UTF-8, a bad state name, a stream finished inside a UTF-8 sequence |
| `.json` | 2 | A JSON argument did not parse |
| `.library` | 3 | The library spec was rejected |
| `.limit` | 4 | A push would take the reply past 512 KiB, or a `merge` input is over it. Nothing was added; the stream is still usable |
| `.panic` | 5 | A bug in genui, caught at the boundary. Nothing happened |
| `.unknown` | other | A code from a newer C library |

`message` is for logs, not for users.

Not everything throws:
- Problems in the reply itself are `errors` entries in the result, not exceptions. A one-shot `render` of more than 512 KiB returns a `limit-exceeded` entry (checked); statement, depth and evaluation limits work the same way ([API reference](https://whit3rabbit.github.io/genui/api.html)).
- Decoding the C library's JSON into `RenderResult` can throw a `DecodingError`, not a `GenuiError`. A `catch let e as GenuiError` alone misses it.

NUL characters: a `String` argument passed as a C string (`specJSON`, `optionsJSON`, `render`'s text, `setState`, `merge`, `validate`) is refused with `.invalidArgument` if it contains `\0`, because C would cut it there. `GenuiStream.push` passes bytes with a length, so a NUL is accepted there (checked). The same text can therefore throw through `GenuiLibrary.render` and render through a stream.

## 8. Testing and CI

```bash
cd bindings/swift
./build-xcframework.sh
swift test
```

`Tests/GenuiTests/GenuiTests.swift` uses Swift Testing (13 tests) and reads fixtures from `crates/genui-lang/tests/fixtures` by path, so it runs only inside the checkout:
- the ABI version matches the header;
- the Level 1 program cases (those without a patch or validation rules; the test requires at least 30 to run);
- the system prompt equals lang-core's, byte for byte;
- a stream split inside a character equals a batch render;
- user state survives a re-parse, and actions come back as data;
- merge and validate, including `.unchecked`;
- error codes for bad JSON, a rejected spec, a NUL, the size limit and a truncated UTF-8 sequence;
- a stream that outlives its library.

To keep the build out of the checkout (for example while another session builds there), pass `--scratch-path <dir>` to `swift test`.

CI: the `swift` job in `.github/workflows/ci.yml` runs on `macos-15`, installs `aarch64-apple-darwin` and `x86_64-apple-darwin`, then runs `./build-xcframework.sh && swift test`. It cannot run under `act`, so run those two commands on a Mac. No iOS slice is built in CI. More in [Testing](https://whit3rabbit.github.io/genui/testing.html).

## 9. Not done

From `bindings/swift/README.md`:
- Release distribution (the zip and `url:` binary target in section 2).
- iOS slices built and tested.
- Library functions of your own. A function genui does not implement reads null with a `runtime-error`, because the C ABI has no host callback. The [built-in ones](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions) work.
- An `AsyncSequence` of frames. Today the host decides when to render (section 4).

Also missing from the C ABI, so from Swift: a call that resets state to its defaults (section 4 reads them from a one-shot render instead).
