# Introduction

**genui** turns model output into interactive UI. It parses [OpenUI Lang](https://github.com/thesysdev/openui/blob/main/spec/language.md) in Rust and returns a JSON tree that your app draws with its own components.

## Live example

Switch temperature units, then compare the OpenUI source with the JSON result.

<!-- demo:weather -->

## How it works

1. **Describe your components.** A [library spec](https://whit3rabbit.github.io/genui/api.html#1-the-library-spec) lists the props your app can draw. Use the same file to generate the model's system prompt.
2. **Render a reply.** Push text into a stream as the model writes it. Call `finish` when the reply ends. You get a tree of `{ type, props }` nodes, plus errors and diagnostics.
3. **Connect your views.** Map each type to a view you trust. Write user input back to the stream and draw the new tree. Your app decides which actions can call tools or open links.

The example runs genui in your browser through WebAssembly. This site draws the card and supplies sample data. No weather service or language model is involved.

## Language bindings

Choose your platform for install commands, imports and a first render.

<!-- languages -->

## Next steps

- Follow the [quickstart](https://whit3rabbit.github.io/genui/quickstart.html) to render a message without a model.
- Explore the [component examples](https://whit3rabbit.github.io/genui/components.html) to see bindings and actions in use.
- Follow the [integration guide](https://whit3rabbit.github.io/genui/integrating.html) to add streaming and error handling to an existing app.
