## Add to your project

For Node 22.18+ with ES modules, build the WebAssembly file and install the local package from your app directory. Use a symlink so Node can strip TypeScript outside `node_modules`.

```bash
rustup target add wasm32-unknown-unknown
(cd ../genui/bindings/typescript && npm run build:wasm)
npm install ../genui/bindings/typescript
```

## First render

Save as `hello.mts` and run `node hello.mts`. For a browser, use the [browser loader](https://whit3rabbit.github.io/genui/typescript.html#browser) instead of Node's file APIs.

```ts
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { loadGenui } from "genui";

const require = createRequire(import.meta.url);
const bytes = await readFile(require.resolve("genui/genui_ffi.wasm"));
const genui = await loadGenui(bytes);
const lib = genui.library(await readFile("library.json", "utf8"));
try {
  console.log(lib.render('root = Text("Hello, genui!")').root);
} finally {
  lib.free();
}
```
