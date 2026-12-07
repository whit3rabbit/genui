#!/bin/sh
# Builds the genui-ffi static library the cgo directives in genui.go link:
# <repo>/target/release/libgenui_ffi.a. `go build` and `go test` never rebuild it, so run
# this after every change to the Rust code. --target-dir pins the output to <repo>/target
# even when CARGO_TARGET_DIR points elsewhere, since genui.go names that path.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
cargo build --locked --quiet --release -p genui-ffi --lib --target-dir "$root/target"
