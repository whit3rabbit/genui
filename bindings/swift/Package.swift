// swift-tools-version: 6.0
// Swift binding over genui's C ABI (crates/genui-ffi/include/genui.h).
//
// GenuiFFI.xcframework is built from this checkout by build-xcframework.sh and is not
// committed. A release can publish it as a zip and switch the binaryTarget to
// `url:` + `checksum:`.
import PackageDescription

let package = Package(
    name: "Genui",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "Genui", targets: ["Genui"]),
    ],
    targets: [
        .binaryTarget(name: "CGenui", path: "GenuiFFI.xcframework"),
        .target(name: "Genui", dependencies: ["CGenui"]),
        .testTarget(name: "GenuiTests", dependencies: ["Genui"]),
    ]
)
