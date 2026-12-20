# genui for Go hosts

The Go package in [`bindings/go`](../bindings/go) wraps genui's C ABI ([`crates/genui-ffi/include/genui.h`](../crates/genui-ffi/include/genui.h)) with cgo. It uses the standard library only.

Related: [API reference](https://whit3rabbit.github.io/genui/api.html) for the JSON shapes and error codes, [Swift](https://whit3rabbit.github.io/genui/swift.html) for the binding this one mirrors.

## 1. Layout

| Path | What |
| --- | --- |
| `bindings/go/go.mod` | Module `github.com/whit3rabbit/genui/bindings/go`, `go 1.22`, no requirements |
| `bindings/go/build.sh` | `cargo build --release -p genui-ffi --lib` into `<repo>/target` |
| `bindings/go/genui.go` | cgo directives, `GenuiError`, `Library`, `Stream`, `Merge`, `Validate`, `ABIVersion` |
| `bindings/go/types.go` | `RenderResult`, `LangError`, `Diagnostic`, `ValidationResult`, `ToolCall`, `ToolCalls`, `QueryStatus`, `Dispatch`, `HostEvent` |
| `bindings/go/genui_test.go` | `go test` suite (section 6) |

## 2. Building

Requires Go 1.22 or later, a C compiler (cgo), and Rust. Only macOS (arm64) has been tested.

```bash
cd bindings/go && ./build.sh && go vet ./... && go test -count=1 -race ./...
```

The cgo directives in `genui.go` name `${SRCDIR}/../../target/release/libgenui_ffi.a` and `${SRCDIR}/../../crates/genui-ffi/include`, so no `CGO_CFLAGS` or `CGO_LDFLAGS` are needed. The extra system libraries come from `cargo rustc --release -p genui-ffi --crate-type staticlib -- --print native-static-libs`: on macOS `-lSystem -lc -lm` (Go already links `libSystem`, so the directive lists `-lc -lm`). The Linux list (`-lgcc_s -lutil -lrt -lpthread -lm -ldl -lc`) is Rust's usual one for `linux-gnu` and has not been run. Windows has no directive.

`go build` and `go test` never rebuild the Rust archive. Run `build.sh` after every Rust change, and pass `-count=1` so a cached test result is not reused. `build.sh` passes `--target-dir <repo>/target`, so `CARGO_TARGET_DIR` does not move the archive away from where `genui.go` looks.

From another module, point at the checkout:

```
require github.com/whit3rabbit/genui/bindings/go v0.0.0
replace github.com/whit3rabbit/genui/bindings/go => ../genui/bindings/go
```

The module is not published, and fetching it with `go get` would not bring the archive.

## 3. The API

| Go | C |
| --- | --- |
| `ABIVersion() uint32`, `ExpectedABIVersion` | `genui_abi_version`, `GENUI_ABI_VERSION` |
| `NewLibrary(specJSON) (*Library, error)`, `(*Library).Close()` | `genui_library_new`, `genui_library_free` |
| `lib.Prompt(optionsJSON)`; `""` passes NULL | `genui_prompt` |
| `lib.Render(text, isFinal)`, `lib.RenderJSON(text, isFinal)` | `genui_render` |
| `lib.RepairPrompt(text)`; `""` when there is nothing to fix | `genui_repair_prompt` |
| `lib.NewStream() (*Stream, error)`, `(*Stream).Close()` | `genui_stream_new`, `genui_stream_free` |
| `s.Push(string)`, `s.PushBytes([]byte)` | `genui_stream_push` |
| `s.Render()`, `s.RenderJSON()`, `s.Finish()`, `s.FinishJSON()` | `genui_stream_render`, `genui_stream_finish` |
| `s.SetState(name, valueJSON)` | `genui_stream_set_state` |
| `s.SetEnv(envJSON)` | `genui_stream_set_env` ([clock, zone, seed](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions)) |
| `s.ToolCalls() (*ToolCalls, error)` | `genui_stream_tool_calls` |
| `s.ToolResult(id, resultJSON)`, `s.ToolError(id, message)` | `genui_stream_tool_result` |
| `s.Dispatch(pointer, form)`, `s.DispatchLabel(label, form)` | `genui_stream_dispatch` (pointer NULL for `DispatchLabel`) |
| `s.Invalidate(statement)` | `genui_stream_invalidate` |
| `s.SetField(form, name, valueJSON, componentType)` | `genui_stream_set_field` |
| `Merge(current, patch)`, `Validate(valueJSON, rulesJSON)` | `genui_merge`, `genui_validate` |

Optional C strings (`form`, `componentType`, `optionsJSON`) are Go strings where `""` means NULL. A form named `""` cannot be passed.

Values decode the way `encoding/json` decodes into `any`: objects are `map[string]any` (key order lost), numbers `float64` (integers past 2^53 lose precision). The `*JSON` methods return the C library's text unchanged. Pass spec and options as the text you have: the prompt prints schemas in key order, so re-encoding them through a map changes it.

`ValidationResult{Kind, Rule}`: `Kind` is `Valid`, `Invalid` or `Unchecked`. `Unchecked` is the zero value, an unknown result string maps to it, and `IsValid()` is true only for `Valid`. Never treat `Unchecked` as valid.

## 4. Errors

`*GenuiError{Code, Message}` for every non-zero return; `Code` is `CodeInvalidArgument` (1), `CodeJSON`, `CodeLibrary`, `CodeLimit`, `CodePanic` (5), or a raw newer code. Use `errors.As`. A string argument passed as a C string is refused with `CodeInvalidArgument` if it holds a NUL; `Push` and `PushBytes` send bytes with a length, so a NUL reaches the parser there. A call on a closed handle returns `CodeInvalidArgument`. Decoding a result can fail with an `encoding/json` error instead. Problems in the reply itself are `Errors` entries, not Go errors. `message` is for logs, not users.

## 5. Threads and memory

- The C library keeps its last error per OS thread, and Go may move a goroutine between threads between two cgo calls. Every call runs under `runtime.LockOSThread` from the C call to the `genui_last_error` read (`call` in `genui.go`).
- `Library` may be shared by goroutines. Calls hold a read lock, so renders run in parallel; `Close` takes the write lock and never frees the handle under a running call.
- `Stream` serializes its calls with a mutex. The C stream is single-threaded, so sharing one gains nothing.
- Every returned string is copied into Go memory and freed with `genui_string_free` before the method returns. `Close` frees a handle and is safe to call twice; a finalizer frees handles that were never closed. Call `Close` anyway: the finalizer runs only when the Go GC sees pressure on Go memory, not on Rust's.
- A stream keeps its library alive on the C side, so closing the library first is safe.

## 6. Tests

`genui_test.go` (13 tests) reads the fixtures from `crates/genui-lang/tests/fixtures` by relative path, so it runs only inside the checkout:
- the ABI version matches the header;
- the Level 1 program cases without a patch or validation rules (49 run; the test requires 30);
- the prompt equals lang-core's, byte for byte;
- a stream split inside a character equals a batch render;
- user state survives a re-parse, and actions come back as data;
- merge and validate, including `Unchecked`;
- error codes for bad JSON, a rejected spec, NULs, the size limit, a truncated UTF-8 sequence and closed handles;
- a stream that outlives its library;
- one `Library` used by 16 goroutines, each provoking errors and checking the message is its own (run with `-race`);
- the runtime: a query, its result, a mutation from a click inside a form, a label click, a tool error, `Invalidate`;
- finalizers freeing unclosed handles.

CI does not run these yet.
