# genui for TypeScript

OpenUI Lang 1.1 in WebAssembly: genui's C ABI ([`genui.h`](../../crates/genui-ffi/include/genui.h)) compiled for `wasm32-unknown-unknown`, with a TypeScript wrapper. Runs in Node and browsers. No dependencies.

The module imports nothing, so it has no access to the network, files, timers or the page. `test/genui.test.ts` checks that.

See the [TypeScript guide](https://whit3rabbit.github.io/genui/typescript.html) for Node, browsers, bundlers and Web Workers.

## Use

```ts
import { loadGenui, GenuiError, ErrorCode, isComponent } from "genui";

const genui = await loadGenui(wasmBytes);       // bytes of genui_ffi.wasm, or a WebAssembly.Module
const lib = genui.library(librarySpec);         // OpenUI library spec, object or JSON text

const system = lib.prompt({ bindings: true });  // the system prompt for this library

const stream = lib.stream();
for await (const chunk of reply) {
  stream.push(chunk);                           // string or Uint8Array (split UTF-8 is fine)
  draw(stream.render().root);
}
const done = stream.finish();
stream.setState("$sel", "b");                   // user input; defaults never overwrite it

stream.free();
lib.free();

genui.merge(current, patch);                    // edit mode
genui.validate("", { required: true });         // { result: "invalid", rule: "required" }
```

- **Freeing:** handles live in the module's memory, so call `free()`, or `using` in code compiled by `tsc` (Node's type stripping does not support `using`). There is no `FinalizationRegistry`: a handle you never free stays allocated for the life of the instance. A stream keeps its library alive, so freeing the library first is safe. `free()` twice is a no-op; any other call after it throws.
- **Errors** are `GenuiError` with `code` from `ErrorCode` (`invalidArgument`, `json`, `library`, `limit`, `panic`). A string argument containing a NUL character is refused, not cut. `Stream.push` passes bytes with a length, so a NUL there reaches the parser as text.
- **A trap** (a bug in genui: on wasm a Rust panic aborts) makes that instance unusable. Every later call throws `panic`; load a new instance.
- **Threads:** an instance is single-threaded. Each Worker loads its own.
- **`./types`** exports only the JSON types (`RenderResult`, `LangError`, `Json`, guards). A Tauri app that renders in Rust and sends the JSON to its webview can use these without the wasm.

## Intelligent UI components

`npm run build:wasm` also copies the [Intelligent UI spec](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json) and its MIT notice. To enable all 50 components and 59 functions, load `genui/intelligent-ui.json` as the library spec. In Node, use `await readFile(new URL(import.meta.resolve("genui/intelligent-ui.json")), "utf8")` with `readFile` from `node:fs/promises`. In a browser, serve the JSON alongside the WASM file.

See the [loading example](https://whit3rabbit.github.io/genui/wasm.html#load-all-components). Your app supplies the views for the returned component tree.

## Content Security Policy

Compiling WebAssembly in a page needs `'wasm-unsafe-eval'` in `script-src`. If your CSP cannot allow that, run genui in the backend: Rust (`genui-lang`), or Node with this package. Then send the JSON to the page and use `./types` there.

## Build and test

```bash
npm test          # sh build-wasm.sh, then node --test test/*.test.ts
npm run typecheck # tsc -p . (src/ only)
```

Node does not strip types under `node_modules`, so the `.ts` exports work only from a symlinked install (`npm install <path>` or a workspace). A consumer's `tsc` also needs `allowImportingTsExtensions` and `esnext.disposable` in `lib`.

Needs:
- the Rust target: `rustup target add wasm32-unknown-unknown`
- Node 22.18 or later, which runs the `.ts` files directly (type stripping). For that reason `src/` uses only erasable syntax: no enums, namespaces or parameter properties (`erasableSyntaxOnly`).

`build-wasm.sh` writes `genui_ffi.wasm` here, about 1.7 MB (mostly `regex`'s Unicode tables), using the workspace's `wasm` profile (size-optimised, LTO).

The tests run:
- 49 OpenUI conformance cases through the module;
- the lang-core prompt fixture, byte for byte;
- streaming split inside a character;
- errors and limits;
- 2,000 rounds of every call with no memory growth.

## Not done

- Publishing to npm: `package.json` is `private`, and `exports` points at `.ts` sources, which a bundler or Node 22.18+ can load. A published package would ship compiled `.js`, `.d.ts`, and the wasm.
- Custom library functions: they get `null` and a `runtime-error` entry, as over the C ABI.
