# Component library

Try all 50 components in [OpenUI's Intelligent UI library](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json). Each example runs through WebAssembly. Switch to OpenUI to copy the program or JSON to inspect the current result.

See [how to load the spec](https://whit3rabbit.github.io/genui/wasm.html#component-library) or [combine components](https://whit3rabbit.github.io/genui/components.html). The signatures below show positional argument order. A question mark marks an optional prop.

The browser previews implement the options each example uses. They support a small set of icons, bar charts, simple Markdown and superscripts. Links and images use local docs assets.

<!-- catalog -->

## Library functions

The spec also declares [59 functions](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions) for lists, numbers, text, dates and charts. For example, this page counts two completed tasks.

```openui
root = Col([Title("Tasks"), Text(@Count(done) + " completed")])
done = ["Pack", "Check in"]
```

See the [upstream source and license](https://whit3rabbit.github.io/genui/libraries/NOTICE.md).
