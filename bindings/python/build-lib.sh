#!/bin/sh
# Builds genui-ffi as a shared library and copies it into genui/ (git-ignored), where the
# Python package finds it. The manifest has no `cdylib` crate type (docs/WASM.md says why),
# so this overrides the type for one build, as build-wasm.sh does for WebAssembly.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
cargo rustc --locked --quiet -p genui-ffi --lib --release --crate-type cdylib
case "$(uname -s)" in
  Darwin) name=libgenui_ffi.dylib ;;
  MINGW* | MSYS* | CYGWIN*) name=genui_ffi.dll ;;
  *) name=libgenui_ffi.so ;;
esac
# Copies from <repo>/target: CARGO_TARGET_DIR is ignored, as in build-wasm.sh.
cp "target/release/$name" "$here/genui/$name"
echo "$here/genui/$name"
