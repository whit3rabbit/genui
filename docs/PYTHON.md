# genui for Python hosts

The package in [`bindings/python`](../bindings/python) wraps genui's C ABI ([`crates/genui-ffi/include/genui.h`](../crates/genui-ffi/include/genui.h)) with `ctypes`. It uses the standard library only and runs on CPython 3.9 or later (tested on 3.9.6 and 3.15.2).

Related: [API reference](https://whit3rabbit.github.io/genui/api.html) for the JSON shapes and error codes, [Testing](https://whit3rabbit.github.io/genui/testing.html) for every suite.

## 1. Layout

| Path | What |
| --- | --- |
| `bindings/python/build-lib.sh` | Builds `genui-ffi` as a shared library and copies it into `genui/` (git-ignored) |
| `bindings/python/genui/__init__.py` | `Genui`, `Library`, `Stream`, `GenuiError`, `ErrorCode`, `ABI_VERSION` |
| `bindings/python/genui/_types.py` | `TypedDict`s for the JSON: `RenderResult`, `LangError`, `ToolCall`, `ToolCalls`, `QueryStatus`, `Dispatch`, `HostEvent`, `ValidationResult` |
| `bindings/python/tests/test_genui.py` | `unittest` suite (section 6) |
| `bindings/python/examples/eval_local.py` | Measures how well a local model writes pages (section 7) |
| `bindings/python/tests/test_eval_local.py` | That script against a scripted server |

## 2. The shared library

`crates/genui-ffi/Cargo.toml` declares `crate-type = ["staticlib", "rlib"]` and no `cdylib` ([WebAssembly](https://whit3rabbit.github.io/genui/wasm.html) says why). `build-lib.sh` overrides the type for one build, as `build-wasm.sh` does:

```bash
cargo rustc --locked -p genui-ffi --lib --release --crate-type cdylib
```

It then copies `target/release/libgenui_ffi.dylib` (macOS), `libgenui_ffi.so` (Linux) or `genui_ffi.dll` (Windows) into `bindings/python/genui/`. Like `build-wasm.sh`, it reads `<repo>/target` and ignores `CARGO_TARGET_DIR`.

`Genui(path=None)` loads, in order: `path`, the `GENUI_LIB` environment variable, then the copy next to `genui/__init__.py`. It searches nowhere else (not the working directory, not the system library path), so the library loaded is the one the host named. It then checks `genui_abi_version()` against `ABI_VERSION` and raises `GenuiError` on a mismatch.

There is no `pyproject.toml` yet: put `bindings/python` on `sys.path` or `PYTHONPATH`.

## 3. The API

```python
from genui import Genui, GenuiError

g = Genui()
with g.library(spec_json) as lib:           # JSON text or a dict
    prompt = lib.prompt({"toolCalls": True})
    r = lib.render(reply_text)              # is_final=True by default
    with lib.stream() as s:
        for chunk in chunks:                # str or bytes; UTF-8 may split across chunks
            s.push(chunk)
            frame = s.render()
        final = s.finish()
        for call in s.tool_calls()["calls"]:
            s.tool_result(call["id"], run_tool(call["tool"], call["args"]))
        d = s.dispatch("/props/children/0/props/action", form="f")
        for event in d["events"]:
            handle(event)                   # open_url, continue_conversation, custom
g.merge(current, patch)
g.validate("", {"required": True})          # {"result": "invalid", "rule": "required"}
```

| TypeScript | Python |
| --- | --- |
| `await loadGenui(bytes)` | `Genui(path=None)` |
| `genui.abiVersion()` | `g.abi_version()` |
| `genui.library(spec)` | `g.library(spec)` |
| `lib.prompt(options?)` | `lib.prompt(options=None)` |
| `lib.render(text, isFinal)` | `lib.render(text, is_final=True)` |
| `lib.repairPrompt(text)` | `lib.repair_prompt(text)` |
| `lib.stream()` | `lib.stream()` |
| `s.push`, `render`, `finish` | same names |
| `s.setState(name, value)` | `s.set_state(name, value)` |
| `s.setEnv(env)` | `s.set_env(env)` (no `localEnv`: build `offsets` from `zoneinfo`) |
| `s.toolCalls()` | `s.tool_calls()` |
| `s.toolResult(id, value)`, `toolError(id, msg)` | `s.tool_result(id, value)`, `s.tool_error(id, msg)` |
| `s.dispatch(pointer, { form, label })` | `s.dispatch(pointer, form=None, label=None)` |
| `s.invalidate(name)` | `s.invalidate(name)` |
| `s.setField(form, name, value, type?)` | `s.set_field(form, name, value, component_type=None)` |
| `.free()`, `using` | `.close()`, `with`, or garbage collection |

Results are what `json.loads` returns: plain dicts and lists in genui's key order. The `TypedDict`s describe them for type checkers and do not check anything at run time. JSON keys stay camelCase (`humanFriendlyMessage`, `formState`), as on the wire.

Specs and prompt options given as `str` pass through as written; a dict is encoded with `json.dumps` in its insertion order. Either keeps schema key order, which the prompt prints. Values (`set_state`, `tool_result`, `set_field`, `validate`) are encoded with `json.dumps(allow_nan=False)`.

## 4. Threads and memory

- Every call into a handle and its `close()` take the handle's lock. A `close()` from one thread waits for a running call on another, and a later call raises `GenuiError` ("closed"). The C contract that a stream is used by one thread at a time holds without the host's help.
- That lock also makes calls on one `Library` run one at a time. `ctypes` releases the GIL during a call, so for parallel renders give each thread its own `Library`.
- The C error message is thread-local. Each method reads it right after the failing call on the same thread, with nothing in between.
- Every returned string is copied into a Python `str` and freed with `genui_string_free` before the method returns. Handles are freed by `close()`, by leaving a `with` block, or when collected. `close()` twice is safe.
- A stream keeps its library alive on the C side, so closing the `Library` first is safe.

## 5. Errors

`GenuiError` has `code` (an `ErrorCode` for 1 to 5, else the raw int) and `message`:

| `code` | When |
| --- | --- |
| `INVALID_ARGUMENT` (1) | A NUL or a lone surrogate in a string argument, bytes that are not UTF-8 at `finish`, a bad state name, a pointer that names no action, a tool id that is not an int in `[0, 2**64)`, a closed handle, a library ABI mismatch, no shared library found |
| `JSON` (2) | A JSON argument did not parse, or a value `json.dumps` refuses (NaN, a set) |
| `LIBRARY` (3) | The library spec was rejected |
| `LIMIT` (4) | A push would take the reply past 512 KiB; nothing was added |
| `PANIC` (5) | A bug in genui, caught at the boundary |

`ctypes.CDLL` raises `OSError` when the file at the path is missing or is not a loadable library. Problems in the reply itself are `errors` entries in the result, not exceptions. A validation result of `"unchecked"` is never valid.

NUL: every `str` passed as a C string is refused if it contains `\0`. `Stream.push` sends bytes with a length, so a NUL in a pushed chunk reaches the parser.

## 6. Testing

```bash
cd bindings/python
./build-lib.sh
python3 -m unittest discover -s tests -v
```

The suite reads fixtures from `crates/genui-lang/tests/fixtures` by path, so it runs only inside the checkout. It covers: the ABI version; the Level 1 program cases without a patch or rules (49 today; at least 30 must run); the prompt byte for byte; a stream split inside a UTF-8 character; user state; actions as data; merge and validate with `unchecked`; the runtime (queries, a mutation that suspends an action, forms, `continue_conversation`, `tool-not-found`, invalidate); error codes, NUL refusal and closed handles; a count of `genui_string_free` and handle frees; peak RSS over 2,000 rounds of every call (it fails when `genui_string_free` is skipped); and closing a library while threads render.

CI: no job yet. The proposed job (Linux, like `typescript`) installs Rust stable and runs `./build-lib.sh && python3 -m unittest discover -s tests -v` in `bindings/python` with the runner's `python3`.

## 7. Measuring a local model

`examples/eval_local.py` asks a model for 20 pages with 3 seeds, in OpenUI Lang and in JSX ([JSX pages](https://whit3rabbit.github.io/genui/jsx.html)), and lets it repair each bad page once. It prints how many came out clean before and after the repair, how many can be used (a control or a button), and the prompt and reply tokens. It needs an OpenAI-compatible server on this machine; any other address needs `--allow-remote`.

```bash
cd bindings/python
./build-lib.sh
python3 examples/eval_local.py --out replies.jsonl     # --url, --model, --formats, --seeds, --prompts
```

"Clean" means that genui found nothing to repair. It does not mean that the page is good or the arithmetic right: read the replies. With your own library, pass `--library`, since the numbers depend on it.

## 8. Not done

- Packaging: no `pyproject.toml`, no wheel with the shared library inside.
- Library functions of your own: A function genui does not implement reads null with a `runtime-error`, because the C ABI has no host callback. The [built-in ones](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions) work.
- Windows: `build-lib.sh` names `genui_ffi.dll`, but nothing has run on Windows.
