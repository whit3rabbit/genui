#!/bin/sh
# Builds genui-ffi as a WebAssembly module into this folder (genui_ffi.wasm, git-ignored).
# Needs the wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
cargo rustc --locked --quiet -p genui-ffi --lib --profile wasm \
  --target wasm32-unknown-unknown --crate-type cdylib
cp target/wasm32-unknown-unknown/wasm/genui_ffi.wasm "$here/genui_ffi.wasm"
