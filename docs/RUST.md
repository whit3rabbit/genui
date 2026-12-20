# Rust and Tauri hosts

How to use `genui-lang` from Rust, including the backend of a Tauri v2 app. A Rust host calls the core directly: no C ABI, no WebAssembly, no JSON round trip until you choose to make one.

Related docs: [API reference](https://whit3rabbit.github.io/genui/api.html) for every JSON shape and error code, [Architecture](https://whit3rabbit.github.io/genui/architecture.html) for the internals, [TypeScript](https://whit3rabbit.github.io/genui/typescript.html) for `types.ts`, and the [JSON schemas](https://whit3rabbit.github.io/genui/api.html#json-schemas).

## Contents

1. [Add the dependency](https://whit3rabbit.github.io/genui/rust.html#1-add-the-dependency)
2. [The API in one table](https://whit3rabbit.github.io/genui/rust.html#2-the-api-in-one-table)
3. [Load a library](https://whit3rabbit.github.io/genui/rust.html#3-load-a-library)
4. [Render a whole reply](https://whit3rabbit.github.io/genui/rust.html#4-render-a-whole-reply)
5. [Stream a reply](https://whit3rabbit.github.io/genui/rust.html#5-stream-a-reply)
6. [State](https://whit3rabbit.github.io/genui/rust.html#6-state)
7. [The JSON the other bindings return](https://whit3rabbit.github.io/genui/rust.html#7-the-json-the-other-bindings-return)
8. [System prompt](https://whit3rabbit.github.io/genui/rust.html#8-system-prompt)
9. [Edit mode: merge](https://whit3rabbit.github.io/genui/rust.html#9-edit-mode-merge)
10. [Validation rules](https://whit3rabbit.github.io/genui/rust.html#10-validation-rules)
11. [Custom functions: `Host`](https://whit3rabbit.github.io/genui/rust.html#11-custom-functions-host)
12. [Threads and ownership](https://whit3rabbit.github.io/genui/rust.html#12-threads-and-ownership)
13. [Performance](https://whit3rabbit.github.io/genui/rust.html#13-performance)
14. [Tauri v2](https://whit3rabbit.github.io/genui/rust.html#14-tauri-v2)
15. [Gotchas](https://whit3rabbit.github.io/genui/rust.html#15-gotchas)

## 1. Add the dependency

```toml
[dependencies]
genui-lang = "0.3"
serde_json = { version = "1", features = ["preserve_order"] }
indexmap = "2"   # only if you implement `Host` (its argument is an IndexMap)
```

To use a revision from the repository, choose a Git or path dependency instead.

```toml
genui-lang = { git = "https://github.com/whit3rabbit/genui" }
# or, next to a checkout:
genui-lang = { path = "../genui/crates/genui-lang" }
```

`genui-lang` depends on `serde`, `serde_json` (with `preserve_order`), `indexmap` and `regex`, nothing else (`crates/genui-lang/Cargo.toml`). Cargo unifies features, so `preserve_order` is on for every `serde_json` in your build. That changes iteration order of `serde_json::Map` in your own code from sorted to insertion order. Keep the feature in your own manifest so the dependency is visible.

**MSRV is 1.82** (`rust-version` in the root `Cargo.toml`). genui's own code builds on 1.82, but `indexmap` 2.14 (what a fresh lock resolves today) needs 1.85. A host pinned to 1.82 pins `indexmap` in its own lock, as genui's MSRV CI job does:

```bash
cargo update -p indexmap --precise 2.7.1
```

**Debug builds are slow.** Rendering is CPU work, and an unoptimized `genui-lang` is about 7 times slower (measured in [section 13](https://whit3rabbit.github.io/genui/rust.html#13-performance)). During `tauri dev`, optimize dependencies only:

```toml
# Cargo.toml of the app (or src-tauri/Cargo.toml)
[profile.dev.package."*"]
opt-level = 3
```

## 2. The API in one table

Everything below is re-exported from the crate root (`crates/genui-lang/src/lib.rs`).

| Item | What it is |
| --- | --- |
| `Library` | A parsed library spec: `Library::from_json(&str)` or `Library::from_value(&serde_json::Value)`. Errors are `LibraryError` (implements `std::error::Error`) |
| `render(text, &lib, final_, &host)` | Parse and render once. Returns `(Rendered, StateStore)` |
| `Stream` | A reply arriving in chunks: `push`, `render`, `finish`, `set_state`, `state`, `text` |
| `Rendered` | `root` (summary tree as `serde_json::Value`, or null), `errors`, `unresolved`, `orphans`, `incomplete`, `diagnostics` (text the parser dropped or cut, [API reference](https://whit3rabbit.github.io/genui/api.html#diagnostics)). `Serialize` |
| `StateStore` | `IndexMap<String, Value>`: `$name` to value |
| `Document` | Lower level: `Document::parse(text, &lib, final_)`, then `initial_state`, `state_over`, `render`, `root_value` |
| `Host`, `NoHost`, `StdHost` | Library functions. `NoHost` has none; `StdHost::new(env)` has the [59 built-in ones](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions), with the clock, time zone and seed in `Env` |
| `system_prompt(&spec, &options)` | The system prompt for a library spec (`serde_json::Value` in, `String` out). `PromptSpec` is the parsed form |
| `repair_prompt(text, &lib, &host)` | The next user message for a model whose finished reply has problems, or `None` |
| `merge(current, patch)` | Edit mode: apply a patch program to a program, by statement name |
| `validate(&value, &rules)` | One field against a rules object: `Validation::{Valid, Invalid(rule), Unchecked(rule)}` |
| `serialize(&value, &lib)` | A root `Value` back to program text (`root = ...`) |
| `prepare(text)` | Strip fences and comments the way the parser does |
| `Value`, `Element`, `Step` | Runtime values. `Value::from_json`, `Value::to_plain_json` |
| `OpenUIError` | One error entry (spec section 8.3). `Serialize`, camelCase |
| `MAX_SOURCE_BYTES`, `MAX_STATEMENTS` | 512 KiB of source, 4096 statements. Evaluation limits are `eval::MAX_STEPS` (200,000), `eval::MAX_ARRAY` (10,000), `eval::MAX_STRING_BYTES` (1 MiB), `eval::MAX_EVAL_DEPTH` (128), parse nesting `parser::MAX_DEPTH` (96) |

## 3. Load a library

The library spec is OpenUI's library JSON: `root`, `components` with signatures, `schema.$defs`, and optional `functions` and `actions` ([API reference](https://whit3rabbit.github.io/genui/api.html)).

`Library` keeps only what validation and evaluation need. The prompt reads the original spec, so keep the parsed JSON next to it:

```rust
use genui_lang::Library;
use serde_json::Value as Json;

pub struct Genui {
    pub lib: Library,
    pub spec: Json,
}

impl Genui {
    pub fn load(spec_text: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let spec: Json = serde_json::from_str(spec_text)?;
        let lib = Library::from_value(&spec)?;
        Ok(Genui { lib, spec })
    }
}
```

Load it once at startup. `Library::from_value` refuses a spec without `schema`, a component, function or action that uses a reserved name (a built-in such as `Each` or `Set`, or `Query`, `Mutation`, `Action`, `true`, `false`, `null`), and a name that is both a component and a function (`check_names` in `src/library.rs`).

## 4. Render a whole reply

Use this for a reply that arrived in one piece, or a past message being shown again.

```rust
use genui_lang::{render, NoHost};

let reply = "root = Stack([Text(\"Hello\"), Button(\"Go\", @ToAssistant(\"done\"))])";
let (r, state) = render(reply, &g.lib, true, &NoHost);
assert!(r.errors.is_empty());
// r.root:
// {"type":"Stack","props":{"children":[
//   {"type":"Text","props":{"text":"Hello"}},
//   {"type":"Button","props":{"label":"Go",
//     "action":{"actions":[{"action":"ToAssistant","args":["done"]}]}}}]}}
```

`final_ = true` means the reply has ended (spec section 4, rule 7): an unterminated last statement is closed, and errors such as `no-root` are reported. Pass `false` for text that is still arriving.

The model writes `message` and `hint` in each error for itself. Match on `code`; do not show the text to the user ([API reference](https://whit3rabbit.github.io/genui/api.html) lists the codes).

## 5. Stream a reply

`Stream` holds the text so far and the state. Each `render` re-parses the whole buffer, so the frame after `finish` is exactly what a one-shot render of the full text gives (AGENTS.md invariant 3).

```rust
use genui_lang::{NoHost, Stream};

let mut stream = Stream::new();
for chunk in ["root = Stack([Te", "xt(\"Hel", "lo\")])"] {
    stream.push(chunk);
    let frame = stream.render(&g.lib, &NoHost);
    // 1: incomplete=true  root={"type":"Stack","props":{"children":[]}}
    // 2: incomplete=true  root=... {"type":"Text","props":{"text":"Hel"}} ...
    // 3: incomplete=false root=... {"type":"Text","props":{"text":"Hello"}} ...
}
let done = stream.finish(&g.lib, &NoHost);
```

Rules that follow from `src/lib.rs`:

- **A `push` after `finish` starts a new reply.** It clears the buffer and every state value, user input included, without telling you. Use one `Stream` per message.
- **`push` takes `&str`.** If your model client hands you bytes, keep a split UTF-8 sequence for the next chunk yourself (genui-ffi does it in `take_utf8`).
- **`push` has no size limit in Rust.** Past `MAX_SOURCE_BYTES` the next render is `root: null` with a `limit-exceeded` error, and the buffer keeps growing. The C ABI refuses the chunk instead (`genui_stream_push`). Do the same check before `push`: `stream.text().len() + chunk.len() > MAX_SOURCE_BYTES`.

## 6. State

`$name` statements declare state with a default. The host writes user input with `set_state`; later renders never overwrite a name the host set, even when the model's statement for it arrives later (section 5.1).

```rust
use genui_lang::{NoHost, Stream, Value};
use serde_json::json;

let mut s = Stream::new();
s.push("$q = \"\"\nroot = Stack([Input(\"q\", \"Search\", $q), Text($q)])");
s.set_state("$q", Value::Str("pizza".into()));
let r = s.finish(&g.lib, &NoHost);
// Input's value prop: {"$binding":"$q"}; Text: "pizza"; s.state(): {"$q": "pizza"}

// From JSON the webview sent:
s.set_state("$q", Value::from_json(&json!("tacos")));
let r = s.finish(&g.lib, &NoHost);   // finish again, not render: see below
```

- **The name includes the `$`.** `set_state` does not check it. The C ABI accepts only `$` followed by ASCII letters, digits and `_` (`genui_stream_set_state`); apply the same check to anything that came from a webview.
- **After the reply has ended, re-render with `finish`, not `render`.** `render` parses as non-final, so the errors of an unterminated last statement disappear: one reply here gave 1 error from `finish`, 0 from `render` after `set_state`, and 1 again from a second `finish`. Calling `finish` twice is fine. `Stream` has no getter that says whether it was finished, so keep that flag yourself.
- **The one-shot `render` function cannot carry user state.** For a past message with saved input, build a `Stream`, `push` the full text, `set_state` each saved value, then `finish`.
- **There is no "unset".** To reset a name to its default, compute the defaults and write them back (the Tauri `genui_reset_state` command below shows it).

## 7. The JSON the other bindings return

The C ABI, Swift and TypeScript all return `Rendered` plus a `"state"` object (AGENTS.md invariant 6, `render_json` in `crates/genui-ffi/src/lib.rs`). To produce the same JSON from Rust, for a webview or for a test shared with another binding:

```rust
use genui_lang::{Rendered, StateStore};
use serde_json::Value as Json;

pub fn to_json(r: &Rendered, state: &StateStore) -> Json {
    let mut v = serde_json::to_value(r).expect("Rendered always serializes");
    if let Json::Object(m) = &mut v {
        let s: serde_json::Map<String, Json> = state
            .iter()
            .map(|(k, x)| (k.clone(), x.to_plain_json()))
            .collect();
        m.insert("state".into(), Json::Object(s));
    }
    v
}
```

Output for the reply in section 4:

```json
{"root":{"type":"Stack","props":{"children":[...]}},"errors":[],"unresolved":[],"orphans":[],"incomplete":false,"diagnostics":[],"state":{}}
```

This is `RenderResult` in `bindings/typescript/src/types.ts` and `render-result.schema.json` in the [JSON schemas](https://whit3rabbit.github.io/genui/api.html#json-schemas). `to_plain_json` writes whole numbers as JSON integers (`num_json` in `src/value.rs`), as the summary does.

## 8. System prompt

```rust
use genui_lang::system_prompt;
use serde_json::json;

let prompt = system_prompt(&g.spec, &json!({ "bindings": true }))?;
let plain = system_prompt(&g.spec, &serde_json::Value::Null)?; // no options
```

It takes the spec as `serde_json::Value`, not the `Library`. Options (`tools`, `toolCalls`, `bindings`, `editMode`, `inlineMode`, `preamble`, `examples`, `additionalRules`, ...) are listed in the [API reference](https://whit3rabbit.github.io/genui/api.html) and `prompt-options.schema.json`. The output is byte-identical to OpenUI lang-core's on the shared fixture (`tests/prompt.rs`). It follows the key order of the spec, which `preserve_order` keeps; do not round-trip the spec through a type that sorts keys.

## 9. Edit mode: merge

```rust
let current = "root = Stack([a])\na = Text(\"old\")";
let patch = "a = Text(\"new\")";
let merged = genui_lang::merge(current, patch);
// root = Stack([a])
// a = Text("new")
```

Call it once the patch has finished streaming: a half-written `root` would drop statements (`src/merge.rs`). `a = null` in the patch removes `a`. `merge` has no size check of its own; the C ABI refuses inputs over `MAX_SOURCE_BYTES`, and a Rust host should too.

## 10. Validation rules

For input components with `rules` (spec section 5.4). Handle all three cases:

```rust
use genui_lang::{validate, Validation, Value};
use serde_json::json;

let rules = json!({ "required": true, "pattern": "^[a-z]+$" });
match validate(&Value::from_json(&json!("abc")), &rules) {
    Validation::Valid => { /* accept */ }
    Validation::Invalid(rule) => { /* show the failing rule */ }
    Validation::Unchecked(rule) => { /* NOT valid: block, or check another way */ }
}
```

`Unchecked` means the `pattern` could mean something else in ECMAScript than in Rust's `regex` (a lookbehind such as `(?<=a)b` gives `Unchecked("pattern")`). Never fold it into `Valid`, for example with `!matches!(v, Validation::Invalid(_))` (AGENTS.md invariant 4).

## 11. Custom functions: `Host`

A library can declare functions under `schema.functions` (name, `params`, optional `returns`). The model calls them as `@Name(...)`. genui calls your `Host` to evaluate them:

```rust
use genui_lang::{render, Host, Value};
use indexmap::IndexMap;

struct AppHost;

impl Host for AppHost {
    fn call_function(&self, name: &str, args: &IndexMap<String, Value>) -> Result<Value, String> {
        match (name, args.get("text")) {
            ("Upper", Some(Value::Str(s))) => Ok(Value::Str(s.to_uppercase())),
            ("Upper", _) => Ok(Value::Str(String::new())),
            _ => Err(format!("no implementation for @{name}")),
        }
    }
}

let (r, _) = render("root = Stack([Text(@Upper(\"hi\"))])", &g.lib, true, &AppHost);
// Text: "HI"
```

What the evaluator does (`src/eval.rs`):

- `args` is keyed by the parameter names in `params.properties`, in schema order.
- It is called only while rendering. While computing state defaults, every library function reads as null.
- It is called again on every render, and a stream renders many times. Keep it pure and fast, with no I/O and no locks that a render on another thread could hold.
- `Err(text)` becomes a `runtime-error` entry and the value null. With `NoHost`, `@Upper` gives `"@Upper failed: no implementation for @Upper"` and the `Text` that needed it is left out of the tree.
- A result that does not match `returns` is replaced by null with a `runtime-error`.

Only Rust hosts can add functions. `StdHost` already implements those of the Intelligent UI library: in your own `Host`, match your names first, then forward `call_function`, `cost`, `begin_render` and `begin_steps` to a `StdHost` kept for the stream.

## 12. Threads and ownership

Checked by compiling `fn assert<T: Send + Sync>()` against each type, and by moving a `Stream` and an `Arc<Library>` into a spawned thread:

| Type | Send | Sync | Notes |
| --- | --- | --- | --- |
| `Library` | yes | yes | Immutable after load. Share it as `Arc<Library>` or in Tauri managed state |
| `Stream` | yes | yes | `&mut self` for every call that renders, so one writer at a time: wrap in `Mutex` to share |
| `Rendered`, `Value`, `StateStore` | yes | yes | Plain data |
| `NoHost` | yes | yes | |
| `Host` (trait) | no bound | no bound | `render` takes `&dyn Host`. A host you move into another thread must itself be `Send`, plus `Sync` if shared |

`genui-lang` starts no threads and has no global state, so renders of different messages on different threads do not interact. A render blocks its thread until done; the limits in section 2 bound how long.

## 13. Performance

Every render parses and evaluates the whole buffer again (AGENTS.md invariant 3). A reply streamed in `n` chunks with a render after each costs about `n` one-shot renders of growing size, so the total grows with the square of the reply's length.

Measured on an Apple M4 Max, rustc 1.98.1, with the scratch program described below. The reply is one `root = Stack([...])` over N `Text` statements, about 50 bytes each; the streamed case pushes 64-byte chunks and calls `render` after each, then `finish`.

| Reply | Build | One-shot `render` | Streamed: renders, total time |
| --- | --- | --- | --- |
| 2.3 KB, 51 statements | release | 0.12 ms | 37 renders, 3.1 ms |
| 24.7 KB, 501 statements | release | 1.2 ms | 386 renders, 302 ms |
| 313 KB, 4001 statements | release | 10.2 ms | not run |
| 24.7 KB, 501 statements | debug | 8.1 ms | 386 renders, 1.80 s |
| 24.7 KB, 501 statements | debug, `[profile.dev.package."*"] opt-level = 3` | 1.2 ms | 386 renders, 281 ms |

Each one-shot figure is the mean of 20 runs (5 for the 313 KB case), timed with `std::time::Instant`; one machine, no warm-up control, so treat them as orders of magnitude.

What follows:

- **Throttle renders while streaming.** Rendering per token makes a long reply quadratic. Render on a timer (the Tauri example below renders at most every 50 ms) and always on `finish`. The webview redrawing the tree also costs; fewer frames help there too.
- **Use `finish` once at the end, never per chunk.**
- **Large one-shot renders belong off the UI thread.** A reply near the 512 KiB limit takes tens of milliseconds in release, more in debug.

## 14. Tauri v2

### Why parse in Rust

The TypeScript binding compiles a WebAssembly module, which needs `'wasm-unsafe-eval'` in the webview's `script-src`. An app whose CSP leaves it out cannot use it. Parsing in the Rust backend avoids that, keeps model output out of the webview until it is a checked summary tree, and lets the backend own the stream. The webview only draws JSON and reports clicks.

The Tauri APIs below (`#[tauri::command]`, `#[tauri::command(async)]`, `State`, `Builder::manage`, `Emitter::emit`, `async_runtime::spawn_blocking`, `listen` and `invoke` in `@tauri-apps/api`, and `OpenerExt::open_url` from `tauri-plugin-opener`) were checked against the Tauri v2 documentation, and the code was type-checked against `tauri` 2.13.0 and `@tauri-apps/api` 2.13.0.

### Backend

One `Genui` in managed state: the library, its spec, and one `Stream` per message. Each message's stream has its own `Mutex`, so a long render of one message does not block another. The outer `Mutex` is held only to look up or insert.

```rust
// src-tauri/src/genui.rs
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use genui_lang::{Document, Library, NoHost, Rendered, StateStore, Stream, Value, MAX_SOURCE_BYTES};
use serde::Serialize;
use serde_json::Value as Json;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

/// One message's reply. `Stream` has no "finished" getter, so the host keeps its own flag.
struct Reply {
    stream: Stream,
    done: bool,
    last_emit: Option<Instant>,
}

pub struct Genui {
    lib: Arc<Library>,
    spec: Json,
    replies: Mutex<HashMap<String, Arc<Mutex<Reply>>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    message_id: String,
    result: Json,
}

/// `Rendered` plus `"state"`: the JSON genui-ffi's `render_json` writes.
fn to_json(r: &Rendered, state: &StateStore) -> Json {
    let mut v = serde_json::to_value(r).expect("Rendered always serializes");
    if let Json::Object(m) = &mut v {
        let s: serde_json::Map<String, Json> = state
            .iter()
            .map(|(k, x)| (k.clone(), x.to_plain_json()))
            .collect();
        m.insert("state".into(), Json::Object(s));
    }
    v
}

const FRAME_EVERY: Duration = Duration::from_millis(50);

impl Genui {
    pub fn new(spec_text: &str) -> Result<Self, String> {
        let spec: Json = serde_json::from_str(spec_text).map_err(|e| e.to_string())?;
        let lib = Library::from_value(&spec).map_err(|e| e.to_string())?;
        Ok(Genui { lib: Arc::new(lib), spec, replies: Mutex::default() })
    }

    /// The system prompt the model gets.
    pub fn prompt(&self) -> Result<String, String> {
        genui_lang::system_prompt(&self.spec, &serde_json::json!({ "bindings": true }))
            .map_err(|e| e.to_string())
    }

    fn reply(&self, message_id: &str) -> Arc<Mutex<Reply>> {
        let mut map = self.replies.lock().unwrap();
        Arc::clone(map.entry(message_id.to_string()).or_insert_with(|| {
            Arc::new(Mutex::new(Reply { stream: Stream::new(), done: false, last_emit: None }))
        }))
    }

    fn existing(&self, message_id: &str) -> Result<Arc<Mutex<Reply>>, String> {
        let map = self.replies.lock().unwrap();
        map.get(message_id).cloned().ok_or_else(|| format!("no reply {message_id}"))
    }

    /// Called by whatever reads the model's reply (not a command).
    pub fn on_chunk(&self, app: &AppHandle, message_id: &str, chunk: &str) -> Result<(), String> {
        let reply = self.reply(message_id);
        let mut r = reply.lock().unwrap();
        if r.done {
            // A push after finish would silently start a new reply and drop user input.
            return Err("reply already finished".into());
        }
        if r.stream.text().len() + chunk.len() > MAX_SOURCE_BYTES {
            return Err("reply passes the source limit; chunk not added".into());
        }
        r.stream.push(chunk);
        if r.last_emit.is_some_and(|t| t.elapsed() < FRAME_EVERY) {
            return Ok(());
        }
        r.last_emit = Some(Instant::now());
        let frame = r.stream.render(&self.lib, &NoHost);
        emit(app, message_id, to_json(&frame, r.stream.state()))
    }

    pub fn on_end(&self, app: &AppHandle, message_id: &str) -> Result<(), String> {
        let reply = self.reply(message_id);
        let mut r = reply.lock().unwrap();
        let frame = r.stream.finish(&self.lib, &NoHost);
        r.done = true;
        emit(app, message_id, to_json(&frame, r.stream.state()))
    }

    /// The chat dropped this message.
    pub fn forget(&self, message_id: &str) {
        self.replies.lock().unwrap().remove(message_id);
    }
}

fn emit(app: &AppHandle, message_id: &str, result: Json) -> Result<(), String> {
    let frame = Frame { message_id: message_id.to_string(), result };
    app.emit("genui:frame", frame).map_err(|e| e.to_string())
}

/// The check genui-ffi makes in `genui_stream_set_state`.
fn is_state_name(name: &str) -> bool {
    name.len() > 1
        && name.starts_with('$')
        && name[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Renders a whole reply once (a past message, or one that arrived in one piece).
#[tauri::command]
pub async fn genui_render(genui: State<'_, Genui>, text: String) -> Result<Json, String> {
    if text.len() > MAX_SOURCE_BYTES {
        return Err("reply too large".into());
    }
    let lib = Arc::clone(&genui.lib);
    tauri::async_runtime::spawn_blocking(move || {
        let (r, state) = genui_lang::render(&text, &lib, true, &NoHost);
        to_json(&r, &state)
    })
    .await
    .map_err(|e| e.to_string())
}

/// User input from a bound prop, or a `@Set` step the webview accepted.
#[tauri::command(async)]
pub fn genui_set_state(
    genui: State<'_, Genui>,
    message_id: String,
    name: String,
    value: Json,
) -> Result<Json, String> {
    if !is_state_name(&name) {
        return Err("not a state name".into());
    }
    let reply = genui.existing(&message_id)?;
    let mut r = reply.lock().unwrap();
    r.stream.set_state(&name, Value::from_json(&value));
    // After the reply ended, re-render final: `render` would hide the last statement's errors.
    let frame = if r.done {
        r.stream.finish(&genui.lib, &NoHost)
    } else {
        r.stream.render(&genui.lib, &NoHost)
    };
    Ok(to_json(&frame, r.stream.state()))
}

/// A `@Reset` step: put each target back to its declared default.
#[tauri::command(async)]
pub fn genui_reset_state(
    genui: State<'_, Genui>,
    message_id: String,
    targets: Vec<String>,
) -> Result<Json, String> {
    let reply = genui.existing(&message_id)?;
    let mut r = reply.lock().unwrap();
    let doc = Document::parse(r.stream.text(), &genui.lib, r.done);
    let defaults = doc.initial_state(&genui.lib, &NoHost);
    for t in targets.iter().filter(|t| is_state_name(t)) {
        let v = defaults.get(t).cloned().unwrap_or(Value::Null);
        r.stream.set_state(t, v);
    }
    let frame = if r.done {
        r.stream.finish(&genui.lib, &NoHost)
    } else {
        r.stream.render(&genui.lib, &NoHost)
    };
    Ok(to_json(&frame, r.stream.state()))
}

/// An `@OpenUrl` step the user clicked: https only, in the system browser.
#[tauri::command(async)]
pub fn genui_open_url(app: AppHandle, url: String) -> Result<(), String> {
    let ok = url.starts_with("https://")
        && url.len() > "https://".len()
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if !ok {
        return Err("only https links open".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}
```

Register it in `lib.rs`. Commands live in their own module because Tauri refuses `pub` commands defined in the crate root (`lib.rs`): the macro's helper names collide (seen as `E0255` when compiling this code there).

```rust
// src-tauri/src/lib.rs
mod genui;

pub fn run() {
    let genui = genui::Genui::new(include_str!("../library.json")).expect("library.json is valid");
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(genui)
        .invoke_handler(tauri::generate_handler![
            genui::genui_render,
            genui::genui_set_state,
            genui::genui_reset_state,
            genui::genui_open_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

Feeding a reply in, from wherever the app reads the model (an HTTP client, an ACP worker):

```rust
use tauri::{AppHandle, Manager};

pub fn stream_reply(app: AppHandle, message_id: String, chunks: Vec<String>) {
    std::thread::spawn(move || {
        let genui = app.state::<genui::Genui>();
        for c in &chunks {
            if genui.on_chunk(&app, &message_id, c).is_err() {
                break;
            }
        }
        let _ = genui.on_end(&app, &message_id);
    });
}
```

Choices made here, and why:

- **Commands are `async` or `#[tauri::command(async)]`.** A plain sync command runs on the main thread, and a render blocks for as long as it takes (section 13). `genui_render` moves the work to Tauri's blocking pool with `spawn_blocking`, which needs owned data: hence `Arc<Library>`.
- **Events, not a command return value, carry streaming frames.** The reply arrives in Rust, not because the webview asked. `app.emit` reaches every webview; with several windows, use `emit_to` with a label. If one command drives the whole reply, a `tauri::ipc::Channel` argument is the alternative Tauri documents for ordered streams.
- **Throttled frames.** At most one render per 50 ms, and always one at the end (`on_end`). A pause in the model's output can leave the last frame up to one chunk behind until the next chunk or the end.
- **The `done` flag** guards against a late chunk after `on_end`, which would make the `Stream` start over and drop the user's input.
- **Lock poisoning:** `unwrap` on a lock panics if a render panicked while holding it. genui-lang is fuzzed (`tests/random.rs`) and must not panic; if one does, it is a bug to report.
- **Custom functions:** swap `NoHost` for your `Host`. It runs inside these locks, on the thread that renders.

**The https check is the only check.** `OpenerExt::open_url` from Rust does not consult the opener plugin's capability scope: in `tauri-plugin-opener` 2.7.3 the scope is checked in the webview-facing command (`src/commands.rs`), not in the Rust API (`src/lib.rs`). So the webview needs no opener permission for this, and should not get `opener:allow-default-urls`, which would let page script open `http:` links directly.

### Webview

Copy `bindings/typescript/src/types.ts` into the frontend (it has no imports and no runtime code besides three shape guards). The command results and the event payload's `result` are `RenderResult`.

```ts
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isAction, isComponent, type ActionStep, type Json, type RenderResult } from "./genui/types";

type Frame = { messageId: string; result: RenderResult };

export async function startGenui(draw: (messageId: string, r: RenderResult) => void) {
  // Returns the unlisten function; call it when the chat view goes away.
  return listen<Frame>("genui:frame", (e) => draw(e.payload.messageId, e.payload.result));
}

export async function renderPast(text: string): Promise<RenderResult> {
  return invoke<RenderResult>("genui_render", { text });
}

/** Runs one step the user triggered. Everything not listed is ignored. */
export async function runStep(
  messageId: string,
  step: ActionStep,
  fillComposer: (text: string) => void,
): Promise<RenderResult | null> {
  const [a0, a1] = step.args;
  switch (step.action) {
    case "ToAssistant":
      // Never send on the user's behalf: put the text in the composer.
      if (typeof a0 === "string") fillComposer(a0);
      return null;
    case "OpenUrl":
      if (typeof a0 === "string") await invoke("genui_open_url", { url: a0 });
      return null;
    case "Set":
      if (typeof a0 !== "string") return null;
      return invoke<RenderResult>("genui_set_state", { messageId, name: a0, value: a1 ?? null });
    case "Reset":
      return invoke<RenderResult>("genui_reset_state", {
        messageId,
        targets: step.args.filter((t): t is string => typeof t === "string"),
      });
    default:
      return null;
  }
}

export function walk(node: Json, visit: (type: string, props: { [k: string]: Json }) => void) {
  if (isComponent(node)) {
    visit(node.type, node.props);
    for (const v of Object.values(node.props)) walk(v, visit);
  } else if (Array.isArray(node)) {
    node.forEach((n) => walk(n, visit));
  } else if (isAction(node)) {
    // An action prop: draw the control, run its steps on click.
  }
}
```

Tauri converts the Rust argument names (`message_id`) to camelCase for `invoke` (`messageId`), and the `Frame` struct uses `rename_all = "camelCase"` to match.

The guards in `types.ts` go by shape, so a plain data object shaped like `{type, props}` also matches. Check the library schema for the prop when it matters (comment in `types.ts`).

### Actions are data

genui never makes a tool call or opens a URL. The host decides what each step does, and may refuse; `Stream::dispatch` ([runtime reference](https://whit3rabbit.github.io/genui/api.html#61-the-runtime)) can run the steps for it and return the effects as events. An action prop is `{ "actions": [{ "action", "args" }] }`; for `Button("Inc", Action([@Set($n, $n + 1), @Reset($n), @OpenUrl("https://x.test"), @ToAssistant("hi", {a: 1})]), "primary", @CopyToClipboard("t"))` with `$n = 1` the steps are:

| Step | `args` | Suggested handling |
| --- | --- | --- |
| `Set` | `["$n", 2]` | The summary shows the value evaluated at render time. `Stream::dispatch` evaluates it when the step runs, as spec 6.3 says; prefer it when a plan has several steps |
| `Reset` | `["$n"]` | Restore defaults (`genui_reset_state` above) |
| `OpenUrl` | `["https://x.test"]` | `https:` only, through the system browser from Rust. Never navigate the webview: the navigation lock and CSP should forbid it anyway |
| `ToAssistant` | `["hi", {"a": 1}]` | Fill the composer with the message for the user to send. Sending it unasked lets a reply post as the user |
| `Run` | `["name"]` | Names a `Query` or `Mutation`. genui never fetches. Through `Stream::dispatch` it becomes a `ToolCall` your host makes and answers with `Stream::tool_result`; otherwise ignore it |
| Custom (`CopyToClipboard`) | `["t"]` | Arguments in the order of the action's `params` in the library. Unknown names: ignore |

A step's arguments are model output. Treat strings as untrusted text: render as text, never as HTML.

### What this does not cover

- **Images and links inside props** are strings the model wrote. If a component draws a URL as an image, apply the app's own image policy before the webview fetches it.
- **Persisting** a message's input across restarts: save `result.state` (or your own copy of what the user set) with the message, then rebuild as in section 6.

## 15. Gotchas

All checked against the code in this repo; the section that shows each is in parentheses.

- `system_prompt` takes the spec as a `serde_json::Value`, not text and not a `Library`. Keep the spec after loading (section 3).
- A `push` after `finish` silently starts a new reply and clears all state (section 5).
- `Stream::push` has no size limit; check `MAX_SOURCE_BYTES` yourself (section 5).
- After `finish`, re-render with `finish`, or the last statement's errors disappear (section 6).
- `Stream` has no "finished" getter and no way to unset a user value (section 6).
- `Validation::Unchecked` is never valid (section 10).
- `Host::call_function` runs on every render and never during state defaults (section 11).
- Streaming cost grows with the square of the reply length: throttle renders (section 13).
- Debug builds render about 7 times slower: optimize dependencies in the dev profile (section 1).
- `pub` Tauri commands cannot live in `lib.rs` (section 14).
