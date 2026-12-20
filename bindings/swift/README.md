# genui for Swift

A Swift package over genui's C ABI ([`genui.h`](../../crates/genui-ffi/include/genui.h)). The static library ships as `GenuiFFI.xcframework`, imported as the `CGenui` module. The `Genui` target wraps it in Swift types.

See the [Swift guide](https://whit3rabbit.github.io/genui/swift.html) for setup and a [SwiftUI renderer](https://whit3rabbit.github.io/genui/swift.html#4-a-swiftui-renderer).

## Use

```swift
import Genui

let lib = try GenuiLibrary(specJSON: libraryJSON)      // share across threads
let system = try lib.prompt(optionsJSON: #"{"bindings": true}"#)

let stream = try lib.makeStream()                       // one thread or task at a time
for try await chunk in reply {
    try stream.push(chunk)                              // or push(bytes:): split UTF-8 is fine
    let frame = try stream.render()
    draw(frame.root)
}
let done = try stream.finish()
try stream.setState("$sel", valueJSON: #""b""#)

if let node = done.root.component {                    // node.type, node.props
    if let steps = node.props["action"]?.actionSteps { /* run or refuse each ActionStep */ }
}

try Genui.merge(current: current, patch: patch)
try Genui.validate(valueJSON: #""""#, rulesJSON: #"{"required": true}"#)   // .invalid(rule: "required")
```

- **Errors** are `GenuiError` with a `code` (`.invalidArgument`, `.json`, `.library`, `.limit`, `.panic`) and a message. A C-string argument (reply text for `render`, spec, options, merge input, state name and value) containing a NUL character is refused, not cut. `GenuiStream.push` passes bytes with a length, so a NUL there reaches the parser as text.
- **Memory:** handles are freed in `deinit`. A stream keeps its library alive.
- **Results:** `RenderResult` is `Codable`. `root` and `state` are `JSONValue`, with `component`, `actionSteps` and `binding` accessors. Those accessors go by shape: a plain data object with the same keys matches too.
- **Validation:** `ValidationResult.unchecked` is never valid. It means the pattern could mean something else in JavaScript.
- **`renderJSON`** returns the C library's JSON text unchanged, for a host that decodes it itself.

## Build and test

```bash
./build-xcframework.sh   # cargo build for each slice, lipo, xcodebuild -create-xcframework
swift test
```

Needs:
- Xcode 16 or later.
- The Rust targets `aarch64-apple-darwin` and `x86_64-apple-darwin`.
- For iOS slices, `aarch64-apple-ios` and `aarch64-apple-ios-sim` as well. The script adds those slices when the targets are installed. So far only the macOS slice has been built and tested.

The xcframework is built from this checkout and is not committed, so a package that depends on this one by path must run the script first.

The tests run:
- the same 49 conformance cases as the TypeScript binding;
- the lang-core prompt fixture, byte for byte;
- streaming split inside a character;
- user state and actions;
- errors and limits;
- a stream that outlives its library.

## Not done

- Distribution: publish the xcframework as a zip on a release and switch the `binaryTarget` to `url:` plus `checksum:`.
- iOS slices: built and tested in CI.
- Custom library functions: they get `null` and a `runtime-error` entry.
- An `async` streaming helper (`AsyncSequence` of frames). Today the caller decides when to render.
