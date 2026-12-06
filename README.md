# genui

A Rust implementation of [OpenUI Lang 1.0](https://github.com/thesysdev/openui/blob/main/spec/language.md), the compact language a model writes to describe a UI built from your own components. One core, used by a Tauri app (Joan) and a Swift app (TurboSpark).

The model writes a program like this:

```
root = Card("Flights", [list])
list = @Each(flights.rows, "f", FlightCard(f.from, f.to, f.price))
flights = Query("search_flights", {from: $from}, {rows: []})
```

genui parses it as it streams in, checks it against your component library, evaluates it, and hands the host a JSON tree to draw with native components. The host owns the renderer and every side effect.

## Crates

| Crate | What it is |
| --- | --- |
| `genui-lang` | Parser, validator, evaluator, edit-mode merge, and the system prompt generator. Depends on `serde`, `serde_json`, `indexmap`, `regex`. |
| `genui-ffi` | C ABI over `genui-lang` (`include/genui.h`): opaque handles, JSON in and out. Builds as `staticlib` and `rlib`. |

## Safety model

Model output is untrusted, so the core is built to be boring:

- No I/O, no network, no threads, no `unsafe` outside the C boundary.
- Actions (`@ToAssistant`, `@OpenUrl`, `@Set`, custom actions) come back as data. genui never runs them. `Query` and `Mutation` never fetch: references read their defaults.
- Every input is bounded: 512 KiB of source, 4096 statements, nesting depth, 200,000 evaluation steps (copying a reused value costs its size), 10,000 array items, 128 levels of evaluation. Past a limit you get an error entry, never a hang or a crash.
- The `pattern` validation rule uses `regex` (linear time) after translating ECMAScript syntax. A pattern whose meaning could differ from JavaScript's comes back `Unchecked`, never valid.

## Use from Rust

```rust
use genui_lang::{Library, NoHost, Stream};

let lib = Library::from_json(&std::fs::read_to_string("library.json")?)?;
let mut stream = Stream::new();
for chunk in model_reply_chunks {
    stream.push(&chunk);
    let frame = stream.render(&lib, &NoHost); // frame.root is the tree to draw
}
let done = stream.finish(&lib, &NoHost);
```

The system prompt for the same library:

```rust
let prompt = genui_lang::system_prompt(&library_json, &serde_json::json!({ "bindings": true }))?;
```

The library file is OpenUI's library spec: `root`, `components` with signatures, `schema.$defs`, and optional `functions` and `actions`. The same file drives validation and the prompt.

## Use from C or Swift

Link `libgenui_ffi.a`, include `crates/genui-ffi/include/genui.h`. The contract (errors, ownership, JSON shapes, threads) is at the top of the header.

```c
GenuiLibrary *lib;
genui_library_new(spec_json, &lib);
GenuiStream *s;
genui_stream_new(lib, &s);
genui_stream_push(s, bytes, len);     /* a UTF-8 sequence may span pushes */
char *frame;
genui_stream_render(s, &frame);       /* JSON: root, errors, state, ... */
genui_string_free(frame);
```

A Rust host with its own C library (TurboSpark) depends on the `rlib` and re-exports the symbols, so the app links one Rust runtime.

## Conformance

`crates/genui-lang/tests/fixtures/1.0` is OpenUI's conformance suite, vendored with its MIT notice.

| Check | Status |
| --- | --- |
| Level 1 fixtures (parse, render, errors, state, merge, streaming) | 59 of 59 |
| Level 2 (`interactions.json`, running actions) | Not run yet |
| System prompt vs lang-core | Byte-identical on swift-lang's shared fixture; other option paths checked against the source |
| Every prefix of every fixture, streamed | Renders without panicking |
| Random inputs (`tests/random.rs`) | 3000 per test run; 500,000 passed in release |

## Develop

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
GENUI_RANDOM_CASES=500000 cargo test --release --test random
```

The C test (`genui-ffi/tests/c_smoke.rs`) needs a C compiler (`cc` or `$CC`). MSRV is 1.82 for genui's own code; the current lock resolves `indexmap` 2.14, which needs 1.85, so the MSRV job pins `indexmap` 2.7.1 before testing.

### CI

`.github/workflows/ci.yml` runs on Linux: fmt, clippy, tests and 100,000 random cases on stable, and the tests on 1.82. It runs locally with [`act`](https://github.com/nektos/act) and Docker (here a Colima profile); `linux/arm64` is for Apple Silicon:

```bash
export DOCKER_HOST="unix://$HOME/.colima/act/docker.sock"
act workflow_dispatch -W .github/workflows/ci.yml \
  -P ubuntu-22.04=catthehacker/ubuntu:act-22.04 \
  --container-architecture linux/arm64 --container-daemon-socket - --no-cache-server \
  --secret-file /dev/null --env-file /dev/null --var-file /dev/null --input-file /dev/null
```

### Publishing

`genui-lang` and `genui-ffi` go to crates.io together, same version (`[workspace.package]` and the `genui-lang` entry in `[workspace.dependencies]`). `.github/workflows/publish.yml` runs on a `v*` tag: the CI checks, a check that the tag names that version, then `cargo publish` for each crate through [trusted publishing](https://crates.io/docs/trusted-publishing) (no stored token). A version already on crates.io is skipped, so a failed run can be re-run.

crates.io sets up trusted publishing only for a crate that exists, so the first release is by hand:

1. `cargo publish -p genui-lang`, then `cargo publish -p genui-ffi`, with an API token that has the `publish-new` scope. Revoke the token afterwards.
2. On each crate's crates.io settings page, add a trusted publisher: owner `whit3rabbit`, repository `genui`, workflow `publish.yml`, environment `release`.
3. In the GitHub repository, create the `release` environment with a required reviewer.

After that, a release is: bump `version` in both places in `Cargo.toml`, commit, `git tag v<version>`, push the tag.

Under `act` the publish job stops at the auth step (act has no OIDC token), which makes it safe to run: `act push -e <event with "ref": "refs/tags/v0.1.0">` and the flags above.

Only Linux arm64 under `act` has run so far. macOS is covered by local runs; Windows and x86_64 have not run.

## Not done

- Level 2 conformance (an action runner).
- Host callbacks for custom library functions over the C ABI (Rust hosts implement `Host`; C hosts get null with a `runtime-error`).
- Constrained decoding (`genui-grammar`), planned for TurboSpark.
