# Quickstart

Start with one component and a fixed reply. Once you can draw the result, replace the string with your model's output.

## Save the library

Download <a href="https://whit3rabbit.github.io/genui/library.json" download>library.json</a> to your app's working directory. This library lets the model write a single `Text` component. Its signature teaches the model how to call it, and the schema checks the argument.

```json
{
  "root": "Text",
  "components": {
    "Text": { "signature": "Text(text: string)" }
  },
  "schema": {
    "$defs": {
      "Text": {
        "properties": { "text": { "type": "string" } },
        "required": ["text"]
      }
    }
  }
}
```

## Install and render

Open your language guide. Each starts with the commands to add genui to an existing project and a snippet that reads this file. The C example embeds the same spec.

<!-- languages -->

Use this reply as the input to the snippet. It is a complete OpenUI program.

```openui
root = Text("Hello, genui!")
```

## Draw the result

Check the render result for errors, unresolved names and error diagnostics. For this example, the `root` field should be exactly this object.

```json
{ "type": "Text", "props": { "text": "Hello, genui!" } }
```

In a browser, map this node to a DOM element. Use `textContent` to display model text literally.

```js
function draw(root, container) {
  if (root?.type === "Text" && typeof root.props?.text === "string") {
    const line = document.createElement("p");
    line.textContent = root.props.text;
    container.replaceChildren(line);
  }
}
```

## Connect a model

Generate the [system prompt](https://whit3rabbit.github.io/genui/api.html#5-prompt-options) from your library. Start with a whole reply in OpenUI Lang. If you also need prose, use the [fenced block recipe](https://whit3rabbit.github.io/genui/integrating.html#5-find-the-program-in-the-reply).

Keep one stream per reply. Call `push` for each chunk and `render` for a partial frame. Call `finish` at the end and after each state change. A new push after `finish` clears the previous reply and its state.

## Add controls

For an interactive page, switch from this one-component spec to the [Intelligent UI library](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json). The slider below writes to `$seats`. The evaluator recomputes the price each time you move it.

<!-- demo:slider -->

See the [integration guide](https://whit3rabbit.github.io/genui/integrating.html#8-state) for how to connect a native control to the same state.
