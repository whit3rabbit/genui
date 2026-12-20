# The WebAssembly module

`genui_ffi.wasm` is the C ABI of [`crates/genui-ffi/include/genui.h`](../crates/genui-ffi/include/genui.h) compiled for `wasm32-unknown-unknown`, plus two memory exports. It imports nothing. This page is for driving it from any wasm host: JavaScript without the wrapper, wasmtime, wasmer, wazero, and so on.

## Component library

The [Intelligent UI spec](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json) defines 50 components and 59 functions. Load the spec once and reuse the library across renders. WebAssembly returns the component tree. Your host draws each node and handles user input.

<!-- picker -->

The [component catalog](https://whit3rabbit.github.io/genui/library.html) covers every component. The previews use a small browser renderer for these examples. Your app can choose its own views and styling.

### Load all components

After [building the module](https://whit3rabbit.github.io/genui/wasm.html#1-building), use the TypeScript package in a Node ES module. The spec ships alongside the binary so apps with a custom library can skip it.

```ts
import { readFile } from "node:fs/promises";
import { loadGenui } from "genui";

const wasm = new URL(import.meta.resolve("genui/genui_ffi.wasm"));
const spec = new URL(import.meta.resolve("genui/intelligent-ui.json"));
const genui = await loadGenui(await readFile(wasm));
const library = genui.library(await readFile(spec, "utf8"));
try {
  const frame = library.render('root = Card([Title("Journey"), Badge("Booked", "success")])');
  console.log(frame.root);
} finally {
  library.free();
}
```

For a browser, serve both files with your app and use the [browser loader](https://whit3rabbit.github.io/genui/typescript.html#browser). Pass the spec text to `genui.library`. For a raw WASM host, pass the same JSON to `genui_library_new`.

### Related guides

- [TypeScript](https://whit3rabbit.github.io/genui/typescript.html): the TypeScript wrapper (`bindings/typescript/src/index.ts`), which is the reference client of the protocol below.
- [API reference](https://whit3rabbit.github.io/genui/api.html): every JSON shape (library spec, render result, error codes, validation, prompt options).
- [Architecture](https://whit3rabbit.github.io/genui/architecture.html): how parsing, streaming, state and the evaluation budget work inside.

Numbers on this page were measured on 2026-12-06 on macOS arm64 with rustc 1.98.1 and Node 22.22.3. Commands are given so you can measure again.

## 1. Building

```bash
rustup target add wasm32-unknown-unknown
cargo rustc --locked -p genui-ffi --lib --profile wasm \
  --target wasm32-unknown-unknown --crate-type cdylib
# output: target/wasm32-unknown-unknown/wasm/genui_ffi.wasm
```

`bindings/typescript/build-wasm.sh` runs exactly this (with `--quiet`) and copies the file to `bindings/typescript/genui_ffi.wasm`.

### Why `--crate-type cdylib` on the command line

`crates/genui-ffi/Cargo.toml` declares `crate-type = ["staticlib", "rlib"]`: the static library is what Swift and C link, the `rlib` lets another Rust crate re-export the symbols. Neither produces a `.wasm` module. `cargo rustc --crate-type cdylib` overrides the crate type for this one build, so the manifest does not have to carry a `cdylib` that every native build would also produce.

### The `wasm` profile

Defined in the workspace root [`Cargo.toml`](../Cargo.toml):

| Setting | Effect |
| --- | --- |
| `inherits = "release"` | Starts from the release profile (optimised, no debug assertions). |
| `opt-level = "s"` | Optimise for size rather than speed. |
| `lto = true` | Whole-program link-time optimisation across `genui-lang`, `regex`, `serde_json` and std; drops unused code. |
| `codegen-units = 1` | One codegen unit, so LLVM sees everything at once. Slower build, smaller output. |
| `strip = true` | Removes symbols and debug info. In the output this means no custom sections at all (no `name`, `producers` or `target_features` section). |
| `panic = "abort"` | A panic aborts. On wasm this is a trap (section 5). |

### Building from outside this workspace

Cargo uses only the profiles of the workspace being built, so a crate that depends on `genui-ffi` from crates.io has no `wasm` profile. Either copy the `[profile.wasm]` block above into your own workspace's `Cargo.toml`, or build with `--release`:

```bash
cargo rustc -p genui-ffi --lib --release --target wasm32-unknown-unknown --crate-type cdylib
```

The `--release` module has the same imports (none) and the same 24 functions, and the example in section 6 runs against it unchanged.

### Size

| Build | Bytes | Measured with |
| --- | --- | --- |
| `--profile wasm` | 1,696,791 | `wc -c < target/wasm32-unknown-unknown/wasm/genui_ffi.wasm` |
| same, gzip `-9` | 602,186 | `gzip -9c ... \| wc -c` |
| `--release` | 2,619,935 | same, of `.../release/genui_ffi.wasm` (includes a 343,835-byte `name` section) |

Of the `wasm` build, the code section is 1,271,295 bytes and the data section 421,188 bytes. Section sizes came from a small Node script that walks the binary's section headers; `wasm-tools objdump` or `wasm-objdump -h` give the same if installed.

### Optional post-processing

`wasm-opt` (Binaryen) was not installed on the machine these numbers came from, so its saving was not measured. To measure it yourself:

```bash
wasm-opt -Os target/wasm32-unknown-unknown/wasm/genui_ffi.wasm -o /tmp/genui_ffi.opt.wasm
wc -c target/wasm32-unknown-unknown/wasm/genui_ffi.wasm /tmp/genui_ffi.opt.wasm
```

After any post-processing, check again that the import list is empty (section 2) and run the TypeScript tests against the result (`bindings/typescript/test/genui.test.ts` reads `bindings/typescript/genui_ffi.wasm`). The repository's build does not run `wasm-opt`.

## 2. Interface

### Imports

None. `WebAssembly.Module.imports(module)` returns `[]`, and `bindings/typescript/test/genui.test.ts` fails if that changes (AGENTS.md invariant 5). Instantiate with an empty import object (`{}` in JavaScript, `[]` in most other hosts).

### Exports

One memory, named `memory`, and 24 functions. The signatures below were read from the module's type, function and export sections (`--profile wasm` build). On wasm32, pointers, `size_t`/`usize` and handles are `i32`; `bool` is passed as `i32`; `int` and `uint32_t` are `i32`.

| Export | wasm signature | C declaration |
| --- | --- | --- |
| `genui_abi_version` | `() -> i32` | `uint32_t genui_abi_version(void)` |
| `genui_alloc` | `(i32 len) -> i32 ptr` | wasm only: `uint8_t *genui_alloc(size_t len)` |
| `genui_dealloc` | `(i32 ptr, i32 len) -> ()` | wasm only: `void genui_dealloc(uint8_t *ptr, size_t len)` |
| `genui_last_error` | `(i32 buf, i32 cap) -> i32 len` | `size_t genui_last_error(char *buf, size_t cap)` |
| `genui_string_free` | `(i32 s) -> ()` | `void genui_string_free(char *s)` |
| `genui_library_new` | `(i32 spec, i32 out) -> i32 rc` | `int genui_library_new(const char *spec_json, GenuiLibrary **out)` |
| `genui_library_free` | `(i32 lib) -> ()` | `void genui_library_free(GenuiLibrary *lib)` |
| `genui_prompt` | `(i32 lib, i32 options, i32 out) -> i32 rc` | `int genui_prompt(const GenuiLibrary *, const char *options_json, char **out)` |
| `genui_render` | `(i32 lib, i32 text, i32 is_final, i32 out) -> i32 rc` | `int genui_render(const GenuiLibrary *, const char *text, bool is_final, char **out)` |
| `genui_repair_prompt` | `(i32 lib, i32 text, i32 out) -> i32 rc` | `int genui_repair_prompt(const GenuiLibrary *lib, const char *text, char **out)` |
| `genui_stream_new` | `(i32 lib, i32 out) -> i32 rc` | `int genui_stream_new(const GenuiLibrary *, GenuiStream **out)` |
| `genui_stream_free` | `(i32 s) -> ()` | `void genui_stream_free(GenuiStream *)` |
| `genui_stream_push` | `(i32 s, i32 bytes, i32 len) -> i32 rc` | `int genui_stream_push(GenuiStream *, const uint8_t *bytes, size_t len)` |
| `genui_stream_render` | `(i32 s, i32 out) -> i32 rc` | `int genui_stream_render(GenuiStream *, char **out)` |
| `genui_stream_finish` | `(i32 s, i32 out) -> i32 rc` | `int genui_stream_finish(GenuiStream *, char **out)` |
| `genui_stream_set_state` | `(i32 s, i32 name, i32 value) -> i32 rc` | `int genui_stream_set_state(GenuiStream *, const char *name, const char *value_json)` |
| `genui_stream_set_env` | `(i32 s, i32 env) -> i32 rc` | `int genui_stream_set_env(GenuiStream *, const char *env_json)` |
| `genui_merge` | `(i32 current, i32 patch, i32 out) -> i32 rc` | `int genui_merge(const char *current, const char *patch, char **out)` |
| `genui_validate` | `(i32 value, i32 rules, i32 out) -> i32 rc` | `int genui_validate(const char *value_json, const char *rules_json, char **out)` |
| `genui_stream_tool_calls` | `(i32 s, i32 out) -> i32 rc` | `int genui_stream_tool_calls(GenuiStream *, char **out)` |
| `genui_stream_tool_result` | `(i32 s, i64 id, i32 result, i32 error, i32 out) -> i32 rc` | `int genui_stream_tool_result(GenuiStream *, uint64_t id, const char *result_json, const char *error, char **out)`. `id` is an `i64`: a `BigInt` in JavaScript |
| `genui_stream_dispatch` | `(i32 s, i32 pointer, i32 form, i32 label, i32 out) -> i32 rc` | `int genui_stream_dispatch(GenuiStream *, const char *pointer, const char *form, const char *label, char **out)` |
| `genui_stream_invalidate` | `(i32 s, i32 statement) -> i32 rc` | `int genui_stream_invalidate(GenuiStream *, const char *statement)` |
| `genui_stream_set_field` | `(i32 s, i32 form, i32 name, i32 value, i32 type) -> i32 rc` | `int genui_stream_set_field(GenuiStream *, const char *form, const char *name, const char *value_json, const char *component_type)` |

`genui_alloc` and `genui_dealloc` live in [`crates/genui-ffi/src/wasm.rs`](../crates/genui-ffi/src/wasm.rs) and exist only when `target_family = "wasm"`. They are not in `genui.h`. Everything else is `crates/genui-ffi/src/lib.rs`, the same code a native host links.

Return codes (`rc`) are those of the header: `0` OK, `1` invalid argument, `2` JSON, `3` library, `4` limit. `5` (`GENUI_ERR_PANIC`) cannot occur in wasm (section 5). The meaning of each function and its JSON is in the [API reference](https://whit3rabbit.github.io/genui/api.html) and the header's comments.

Wasm features: the `--release` build's `target_features` section lists `bulk-memory`, `bulk-memory-opt`, `multivalue`, `mutable-globals`, `nontrapping-fptoint`, `reference-types` and `sign-ext` (the `wasm` build strips that section; the code is compiled for the same target). Node 22, Deno and Bun compiled it (section 6). An engine without one of these features refuses to compile the module.

Memory: the module defines its own memory (it is exported, not imported) with an initial size of 23 pages (1,507,328 bytes) and **no declared maximum**. Section 4 says what that means for a host.

## 3. The memory protocol

A host cannot pass a JavaScript string or a Python `bytes` object to a wasm function. Every argument that is a pointer must point into the module's own memory, and the host puts it there.

### Check the ABI first

Call `genui_abi_version()` once after instantiating and refuse to continue unless it returns the value you were written against (currently `2`, `GENUI_ABI_VERSION` in the header).

### `genui_alloc` and `genui_dealloc`

- `genui_alloc(len)` returns a pointer to `len` uninitialised bytes, aligned to 8.
- It returns `0` (null) when the allocation fails, including any `len` above `0x7fffffff` (Rust's `Layout` refuses sizes over `isize::MAX`). Measured: `genui_alloc(0x80000000)` and `genui_alloc(0xffffffff)` both return 0.
- `genui_alloc(0)` returns a dangling non-null pointer (measured: `1`). Do not read or write through it. Freeing it is a no-op.
- `genui_dealloc(ptr, len)` frees a buffer from `genui_alloc`. It must get the **same `len`** that was allocated. `len == 0` or `ptr == 0` is a no-op.
- Neither function touches the last-error slot, so allocating a buffer to read an error (below) does not clear it.

Alignment 8 is the contract, so a buffer can hold a pointer-sized out slot. Before 2026-12-06 it was 1; the allocator (Rust std's `dlmalloc` on this target) returned multiples of 8 anyway for every size tried, so older modules worked in practice.

### Passing a C string

1. Encode the string as UTF-8.
2. `ptr = genui_alloc(n + 1)`, write the `n` bytes at `ptr`, write `0` at `ptr + n`.
3. Pass `ptr`. The module borrows it for the call only and never keeps it.
4. `genui_dealloc(ptr, n + 1)` after the call.

A NUL byte inside the text would end the C string early, silently. The TypeScript wrapper refuses such a string before calling (`cstr` in `bindings/typescript/src/index.ts`); do the same. Text that is not valid UTF-8 gets `GENUI_ERR_INVALID_ARGUMENT`.

Optional arguments (`options_json` of `genui_prompt`) may be `0` for null.

### Out parameters

Functions that return a string or a handle take a pointer to a 4-byte slot (`char **` or `GenuiLibrary **` on wasm32):

1. `slot = genui_alloc(4)`, write four zero bytes.
2. Pass `slot` as `out`.
3. If the call returns `0`, read the slot as a **little-endian unsigned 32-bit** integer. That is the result pointer or handle.
4. `genui_dealloc(slot, 4)`.

Do not read the slot after a non-zero return code: nothing is written then.

### Reading and freeing a returned string

A returned `char *` is a NUL-terminated UTF-8 string owned by you:

1. Scan from the pointer to the first `0` byte. The bytes before it are the string (JSON, or prompt text for `genui_prompt`, or program text for `genui_merge`).
2. Decode them as UTF-8.
3. `genui_string_free(ptr)` exactly once. Never `genui_dealloc` it: it is a Rust `CString`, freed with its own length computation.

### Reading the last error

After a non-zero return code:

1. `len = genui_last_error(0, 0)`: with a null buffer it only returns the message length in bytes (excluding the NUL).
2. `buf = genui_alloc(len + 1)`.
3. `genui_last_error(buf, len + 1)`: copies the message and a NUL, cut to `cap - 1` bytes if `cap` is too small.
4. Decode `len` bytes from `buf`, then `genui_dealloc(buf, len + 1)`.

Every exported entry point that can fail clears the message when it starts, so read it before the next such call. On wasm the slot is a `thread_local!`, which on `wasm32-unknown-unknown` without threads is one value for the instance.

### Handles

`GenuiLibrary *` and `GenuiStream *` arrive through an out slot and are opaque `i32` values. Pass them back unchanged, never read memory at them, and free each exactly once with `genui_library_free` or `genui_stream_free`. Freeing a library while its streams are open is safe (the stream holds a reference). A stream is used by one caller at a time.

### Pushing stream bytes

`genui_stream_push(stream, bytes, len)` takes raw bytes, not a C string, so no NUL is added: `genui_alloc(len)`, copy the chunk, call, `genui_dealloc(ptr, len)`. A multi-byte UTF-8 character may be split across pushes; the module keeps the incomplete tail (at most 3 bytes) for the next push. `len == 0` is accepted with any pointer. Invalid UTF-8 returns `GENUI_ERR_INVALID_ARGUMENT` and adds nothing. A push that would take the reply past 524,288 bytes returns `GENUI_ERR_LIMIT` and adds nothing. `genui_stream_finish` refuses (invalid argument) a stream that ends inside a UTF-8 sequence.

### `bool` arguments

`is_final` of `genui_render` is a Rust `bool`. Pass exactly `0` or `1`. Any other value is undefined behaviour on the Rust side; nothing checks it.

### Memory growth invalidates views

When the module needs more memory it runs `memory.grow`. In JavaScript the old `ArrayBuffer` is then detached: a `Uint8Array` made before the call has length 0 afterwards (measured). Any call into the module can grow memory, including `genui_alloc`. Take a new view of `memory.buffer` after every call. Hosts that hand out a raw base pointer to linear memory (wasmtime's `data_ptr`, for example) have the same rule: re-fetch it after each call.

### Signed `i32` in JavaScript

JavaScript receives `i32` results as signed numbers. A pointer at or above 2 GiB comes back negative: measured, after growing memory past 2 GiB, `genui_alloc(1000)` returned `-2146949416`. Convert with `>>> 0` before using a returned pointer or length as an offset. Passing a negative number back as an argument is fine (the bits are the same).

## 4. Security properties

- **No I/O.** With no imports, the module has no way to call anything outside itself: no files, network, clock, randomness or host functions. It can only compute on its own memory and return.
- **Memory isolation.** The module can read and write only its own linear memory. Each instance has its own memory, so two instances share nothing. What it can see is what you copied in.
- **The same limits as native.** The code is the same, so the same bounds apply: 512 KiB of source, 4,096 statements, nesting depth, 200,000 evaluation steps, 10,000 array items, 128 levels of evaluation ([evaluation limits](https://whit3rabbit.github.io/genui/architecture.html#limits-and-the-evaluation-budget)). A render of text over 512 KiB returns `0` with a `limit-exceeded` error entry in the result, not `GENUI_ERR_LIMIT`; `genui_stream_push` and `genui_merge` return `GENUI_ERR_LIMIT`.
- **Actions are data.** As natively, `Query`, `Mutation` and actions come back in the JSON and are never run. The module runs the [built-in library functions](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions); there is no host callback for others, so those give `null` and a `runtime-error` entry.

What a host should still limit:

- **Memory.** The module declares no maximum, so it may grow to the wasm32 limit of 4 GiB if the engine allows it. A host cannot add a maximum to a memory the module defines itself, so the cap has to come from the engine: in wasmtime, `StoreLimitsBuilder::memory_size` with `Store::limiter`. In a browser or Node there is no per-instance cap; isolate the module in a Worker you can terminate. When growth is refused, `genui_alloc` returns 0, but an allocation inside a call goes to Rust's allocation-error handler, which aborts (a trap). That last part follows from Rust's defaults and was not run here.
- **Time.** The evaluation budget bounds the work in steps, not in wall-clock time, and the wasm build is slower than native. Measured on 2026-12-06 (Apple Silicon, Node 22, `--profile wasm` module, native `rlib` in release) with a program whose first statement is a 1,000-character string and each later statement is `[previous, previous]`; the budget stops every run with a `runtime-error` entry and a 44-byte root:

  | Statements | Native | Node 22, wasm |
  | --- | --- | --- |
  | 20 | 18 ms | 127 ms |
  | 40 | 43 ms | 631 ms |
  | 100 | 143 ms | 6.2 s |

  The wasm time grows faster than the statement count; the cause was not looked into. Before strings were budgeted (2026-12-06) the 20-statement program produced 35 MB of JSON and took 12.4 s in Node (0.26 s native), most of it V8's garbage collector and `memory.grow`, and the 40-statement one took 68 s and 1.68 GiB. So still run the module where a call can be abandoned: a Worker with a timeout in JavaScript, epoch interruption or fuel in wasmtime.
- **Trust in the bytes.** The module's guarantees hold for a module built from this source. Load it from your own build or a pinned file, and check the import list is empty if you load it from anywhere else.

## 5. Traps

The `wasm` profile sets `panic = "abort"`, and on `wasm32-unknown-unknown` a panic cannot unwind, so `catch_unwind` in `guard` (`lib.rs`) never catches one. A panic is a trap: in JavaScript a `WebAssembly.RuntimeError`, in wasmtime a `Trap` error. There is no `GENUI_ERR_PANIC` in wasm.

After a trap the module's memory may be half-updated (an allocator or a handle in the middle of a change). Discard the instance and every handle from it, and instantiate a new one. Do not call any export on the old instance, not even a free function: the TypeScript wrapper sets `dead` and refuses further calls, and skips its frees too (`Core.run` in `bindings/typescript/src/index.ts`).

A trap is a bug in genui (or a refused memory growth, section 4). Bad input gives an error code or an error entry, never a trap.

Threads: the module is built without the atomics feature and has one memory, not shared. Use an instance from one thread at a time. For parallel work, instantiate one per Worker or per thread.

## 6. A complete example without the wrapper (Node, ESM)

This creates a library, renders a reply, streams a reply in raw bytes with a character split across pushes, reads an error, and frees everything. It was run with Node 22.22.3, Deno and Bun against the `--profile wasm` module, and with Node against the `--release` module.

```js
// Drives genui_ffi.wasm with no wrapper: node example.mjs path/to/genui_ffi.wasm
import { readFileSync } from "node:fs";

const bytes = readFileSync(process.argv[2]);
const { instance } = await WebAssembly.instantiate(bytes, {}); // no imports
const x = instance.exports;

const enc = new TextEncoder();
const dec = new TextDecoder("utf-8", { fatal: true });
// Take a fresh view after every call: memory.grow replaces memory.buffer.
const u8 = () => new Uint8Array(x.memory.buffer);
const view = () => new DataView(x.memory.buffer);

if (x.genui_abi_version() !== 2) throw new Error("unexpected ABI");

// Every buffer we allocate, with its length, so it can be freed with the same length.
const temps = [];
function alloc(len) {
  const ptr = x.genui_alloc(len) >>> 0; // usize comes back as a signed i32
  if (ptr === 0) throw new Error("genui_alloc failed");
  temps.push([ptr, len]);
  return ptr;
}
function cstr(s) {
  if (s.includes("\0")) throw new Error("NUL inside a C string");
  const b = enc.encode(s);
  const ptr = alloc(b.length + 1);
  u8().set(b, ptr);
  u8()[ptr + b.length] = 0;
  return ptr;
}
function slot() {
  const ptr = alloc(4);
  view().setUint32(ptr, 0, true);
  return ptr;
}
const readSlot = (ptr) => view().getUint32(ptr, true);
function freeTemps() {
  for (const [ptr, len] of temps.splice(0)) x.genui_dealloc(ptr, len);
}
function lastError() {
  const len = x.genui_last_error(0, 0) >>> 0; // length query
  const buf = x.genui_alloc(len + 1) >>> 0;
  x.genui_last_error(buf, len + 1);
  const msg = dec.decode(u8().slice(buf, buf + len));
  x.genui_dealloc(buf, len + 1);
  return msg;
}
function check(rc) {
  if (rc !== 0) throw new Error(`genui error ${rc}: ${lastError()}`);
}
function takeString(ptr) {
  const m = u8();
  let end = ptr;
  while (m[end] !== 0) end++;
  const s = dec.decode(m.slice(ptr, end));
  x.genui_string_free(ptr);
  return s;
}

const spec = JSON.stringify({
  root: "Card",
  schema: {
    $defs: {
      Card: {
        type: "object",
        properties: { title: { type: "string" } },
        required: ["title"],
      },
    },
  },
});

try {
  // 1. A library handle.
  const libSlot = slot();
  check(x.genui_library_new(cstr(spec), libSlot));
  const lib = readSlot(libSlot);

  // 2. A render (is_final = 1), result read and freed.
  const out = slot();
  check(x.genui_render(lib, cstr('root = Card("Hello")'), 1, out));
  console.log("render:", takeString(readSlot(out)));

  // 3. A stream fed raw bytes, split inside the two-byte "é".
  const sSlot = slot();
  check(x.genui_stream_new(lib, sSlot));
  const stream = readSlot(sSlot);
  const chunk = enc.encode('root = Card("Café")');
  for (const part of [chunk.subarray(0, 17), chunk.subarray(17)]) {
    const p = alloc(part.length);
    u8().set(part, p);
    check(x.genui_stream_push(stream, p, part.length));
  }
  const fin = slot();
  check(x.genui_stream_finish(stream, fin));
  console.log("stream:", takeString(readSlot(fin)));
  x.genui_stream_free(stream);

  // 4. An error: a spec without `schema`.
  const bad = slot();
  const rc = x.genui_library_new(cstr("{}"), bad);
  console.log("error:", rc, lastError());

  x.genui_library_free(lib);
} finally {
  freeTemps();
}
```

Output:

```
render: {"root":{"type":"Card","props":{"title":"Hello"}},"errors":[],"unresolved":[],"orphans":[],"incomplete":false,"state":{},"diagnostics":[]}
stream: {"root":{"type":"Card","props":{"title":"Café"}},"errors":[],"unresolved":[],"orphans":[],"incomplete":false,"state":{},"diagnostics":[]}
error: 3 missing `schema`
```

The example frees argument buffers in one batch at the end for brevity. A long-running host should free them after each call, as `Core.run` in the wrapper does. A separate run of 2,000 renders, each freeing its argument, slot and result, left `memory.buffer.byteLength` unchanged.

## 7. Other hosts

No non-JavaScript wasm runtime (wasmtime CLI or Python package, wasmer) was installed where this page was written, so the steps below were not run. They are the same protocol as section 3, in the terms most embedding APIs use:

1. Load and compile the module, instantiate it with no imports.
2. Look up the exported memory `memory` and the functions you need by name. Declare their types as in section 2 (all `i32`, except the `i64` `id` of `genui_stream_tool_result`).
3. Call `genui_abi_version` and check it.
4. For each string argument: call `genui_alloc(n + 1)`, write the UTF-8 bytes and a `0` into the memory at that offset (wasmtime and wasmer offer read and write methods on a memory, or a base pointer plus length you must re-fetch after each call), call, then `genui_dealloc(ptr, n + 1)`.
5. For each out parameter: `genui_alloc(4)`, zero it, pass it, read four bytes little-endian after a `0` return, `genui_dealloc(slot, 4)`.
6. For each returned string: read bytes up to the first `0`, decode as UTF-8, then `genui_string_free(ptr)`.
7. On a non-zero code: `genui_last_error(0, 0)` for the length, then the copy into a buffer of `len + 1`.
8. Free handles with `genui_library_free` and `genui_stream_free`.
9. Treat a trap as the end of the instance (section 5).
10. Bound memory and time with the engine's own controls. In wasmtime (Rust API) that is `StoreLimitsBuilder::new().memory_size(bytes)` set through `Store::limiter` for memory, and epoch interruption or fuel for time.

Unsigned integers: a host that types `i32` results as signed integers gives pointers above 2 GiB as negative numbers, as JavaScript does. Mask with `& 0xffffffff` before using one as an offset.
