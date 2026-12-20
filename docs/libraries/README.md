# Component libraries

`intelligent-ui.json` is the spec of OpenUI's Intelligent UI library: 50 components (`Col`, `Card`, `Chart`, `Slider`, `Form`, `Svg`, ...) and 59 functions (`@Append`, `@GroupBy`, `@Format`, `@FormatDate`, ...), root `Col`. It covers the kind of page ChatGPT's Intelligent UI shows, written in OpenUI Lang, not in ChatGPT's own unpublished format. To have a model write it with JSX tags instead, add `"format": "jsx"` ([JSX pages](https://whit3rabbit.github.io/genui/jsx.html)).

- **The functions run in genui.** Every binding has them, and so does any library of yours that declares a function of the same name and parameters. `@Now`, `@Today`, dates with a time, and random values also need an environment: see [API reference](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions).
- **The components are yours to draw.** genui checks props and returns the tree. The [WebAssembly guide](https://whit3rabbit.github.io/genui/wasm.html#component-library) shows how to load all 50 components. The [browser renderer](../../site/assets/components.js) supports the examples in the docs. Check model-supplied URLs and markup before use.
- **The prompt is long**, about 25,000 characters. A small local model may do better with a spec cut to the components you draw: delete entries from `components`, `schema.$defs` and `schema.properties`, and functions from `functions` and `schema.functions`. Keep the order of what remains: arguments map to props by position.

Upstream's 66 example programs are in `crates/genui-lang/tests/fixtures/intelligent-ui/examples`. 63 render without an error. `Chart-8`, `Chart-9` and `Popover-1` use values the spec itself excludes, and are rejected with `type-mismatch`.

Where it came from and under what licence: [MIT notice](https://whit3rabbit.github.io/genui/libraries/NOTICE.md).
