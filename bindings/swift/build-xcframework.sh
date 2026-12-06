#!/bin/sh
# Builds GenuiFFI.xcframework (static library + genui.h + module map) for Package.swift.
# macOS slice: arm64 and x86_64. iOS slices are added when their Rust targets are installed
# (rustup target add aarch64-apple-ios aarch64-apple-ios-sim).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work="$root/target/xcframework"
cd "$root"

build() { cargo build --locked --quiet --release -p genui-ffi --lib --target "$1"; }
lib() { echo "$root/target/$1/release/libgenui_ffi.a"; }

rm -rf "$work" "$here/GenuiFFI.xcframework"
mkdir -p "$work/headers" "$work/macos"
cp crates/genui-ffi/include/genui.h "$work/headers/"
cat > "$work/headers/module.modulemap" <<'MAP'
module CGenui {
    header "genui.h"
    export *
}
MAP

build aarch64-apple-darwin
build x86_64-apple-darwin
lipo -create "$(lib aarch64-apple-darwin)" "$(lib x86_64-apple-darwin)" \
  -output "$work/macos/libgenui_ffi.a"
set -- -library "$work/macos/libgenui_ffi.a" -headers "$work/headers"

installed=$(rustup target list --installed)
if echo "$installed" | grep -qx aarch64-apple-ios && echo "$installed" | grep -qx aarch64-apple-ios-sim; then
  build aarch64-apple-ios
  build aarch64-apple-ios-sim
  set -- "$@" -library "$(lib aarch64-apple-ios)" -headers "$work/headers" \
    -library "$(lib aarch64-apple-ios-sim)" -headers "$work/headers"
else
  echo "iOS targets not installed: macOS slice only" >&2
fi

xcodebuild -create-xcframework "$@" -output "$here/GenuiFFI.xcframework" >/dev/null
echo "$here/GenuiFFI.xcframework"
