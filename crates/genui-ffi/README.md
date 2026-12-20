# genui-ffi

C ABI over [`genui-lang`](https://crates.io/crates/genui-lang) (OpenUI Lang 1.1) for native hosts: opaque handles, JSON strings in and out. Builds as a `staticlib` (link from C, Swift, or anything with a C FFI) and an `rlib` (a Rust crate with its own C library re-exports these symbols, so an app links one Rust runtime).

See the [C and C++ guide](https://whit3rabbit.github.io/genui/c.html) and [C ABI reference](https://whit3rabbit.github.io/genui/api.html#6-c-abi-reference).

The header is [`include/genui.h`](https://github.com/whit3rabbit/genui/blob/main/crates/genui-ffi/include/genui.h). Its first lines are the contract:
1. **Errors:** a non-zero return code, with the message from `genui_last_error` on the same thread.
2. **Ownership:** a borrowed `const char *` argument is never kept. A `char **` result is yours to free with `genui_string_free`.
3. **JSON shapes:** described in the header.
4. **Threads:** a library handle may be shared across threads. A stream is used by one thread at a time.

```c
GenuiLibrary *lib;
if (genui_library_new(spec_json, &lib) != GENUI_OK) { /* genui_last_error(buf, cap) */ }
GenuiStream *s;
genui_stream_new(lib, &s);
genui_stream_push(s, bytes, len);     /* a UTF-8 sequence may span pushes */
char *frame;
genui_stream_render(s, &frame);       /* {"root", "errors", "unresolved", "orphans", "incomplete", "diagnostics", "state"} */
genui_string_free(frame);
genui_stream_free(s);
genui_library_free(lib);
```

Link flags for Rust's standard library: `-lc -lm` on macOS; `-lgcc_s -lutil -lrt -lpthread -lm -ldl -lc` on Linux. For your toolchain, `cargo rustc -p genui-ffi -- --print native-static-libs` prints the exact list.

## WebAssembly

The same crate builds for `wasm32-unknown-unknown` as a module that imports nothing:

```bash
cargo rustc -p genui-ffi --lib --profile wasm --target wasm32-unknown-unknown --crate-type cdylib
```

That build adds `genui_alloc` and `genui_dealloc`, so a JavaScript host can place strings in the module's memory. On wasm a panic is a trap, not `GENUI_ERR_PANIC`, and the instance should not be used after one. The [TypeScript binding](https://whit3rabbit.github.io/genui/typescript.html) wraps the [WebAssembly module](https://whit3rabbit.github.io/genui/wasm.html). The `wasm` profile is defined in the repository's workspace `Cargo.toml`; outside it, use `--release`.

See the [Swift package guide](https://whit3rabbit.github.io/genui/swift.html) for Apple platforms.

MSRV 1.82. MIT.
