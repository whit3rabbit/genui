## Add to your project

Use Xcode 16+ and Swift tools 6.0. Build the macOS framework first. For iOS, install the [additional targets](https://whit3rabbit.github.io/genui/swift.html#ios-slices) before running the build.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
(cd ../genui/bindings/swift && ./build-xcframework.sh)
```

In `Package.swift`, add `.package(path: "../genui/bindings/swift")` to the package dependencies and `.product(name: "Genui", package: "swift")` to your target's dependencies.

## First render

Run this in a macOS command-line target. In a bundled app, add the JSON file as a resource and read it from the bundle.

```swift
import Foundation
import Genui

let spec = try String(contentsOfFile: "library.json", encoding: .utf8)
let library = try GenuiLibrary(specJSON: spec)
let frame = try library.render(#"root = Text("Hello, genui!")"#)
print(frame.root)
```
