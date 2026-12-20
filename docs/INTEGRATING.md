# Adding genui to an app

This guide takes a chat app from no generative UI to a working interactive card. It covers the decisions you make once (how the model delivers UI, which components exist, which actions run), then gives the same recipe in Rust, Swift, TypeScript and C.

The per-language references go deeper: [Rust](https://whit3rabbit.github.io/genui/rust.html) (and Tauri), [Swift](https://whit3rabbit.github.io/genui/swift.html), [TypeScript](https://whit3rabbit.github.io/genui/typescript.html), [WebAssembly](https://whit3rabbit.github.io/genui/wasm.html). Every field, code and option is in the [API reference](https://whit3rabbit.github.io/genui/api.html).

Each recipe in section 13 was compiled and run against this repository (2026-12-20) with the library and reply in sections 3 and 5. The Rust, Swift and TypeScript recipes print the same result; the C one prints the whole JSON.

## Contents

1. [The plan](https://whit3rabbit.github.io/genui/integrating.html#1-the-plan)
2. [Choose how the model delivers UI](https://whit3rabbit.github.io/genui/integrating.html#2-choose-how-the-model-delivers-ui)
3. [Write the component library](https://whit3rabbit.github.io/genui/integrating.html#3-write-the-component-library)
4. [Generate the system prompt](https://whit3rabbit.github.io/genui/integrating.html#4-generate-the-system-prompt)
5. [Find the program in the reply](https://whit3rabbit.github.io/genui/integrating.html#5-find-the-program-in-the-reply)
6. [Render while streaming, then keep a stream](https://whit3rabbit.github.io/genui/integrating.html#6-render-while-streaming-then-keep-a-stream)
7. [Draw the tree](https://whit3rabbit.github.io/genui/integrating.html#7-draw-the-tree)
8. [State](https://whit3rabbit.github.io/genui/integrating.html#8-state)
9. [Actions](https://whit3rabbit.github.io/genui/integrating.html#9-actions)
10. [Errors](https://whit3rabbit.github.io/genui/integrating.html#10-errors)
11. [Limits and threads](https://whit3rabbit.github.io/genui/integrating.html#11-limits-and-threads)
12. [Test checklist](https://whit3rabbit.github.io/genui/integrating.html#12-test-checklist)
13. [Recipes](https://whit3rabbit.github.io/genui/integrating.html#13-recipes): [Rust](https://whit3rabbit.github.io/genui/integrating.html#rust), [Swift](https://whit3rabbit.github.io/genui/integrating.html#swift), [TypeScript](https://whit3rabbit.github.io/genui/integrating.html#typescript), [C](https://whit3rabbit.github.io/genui/integrating.html#c), [other languages](https://whit3rabbit.github.io/genui/integrating.html#other-languages)

## 1. The plan

1. Decide where the program lives in a reply: the whole reply, a fenced block, or a tool call (section 2).
2. Write a library: the components your app can draw, in OpenUI's library format (section 3).
3. Generate the system prompt from that library and send it with your own (section 4).
4. For each reply, find the program text (section 5) and render it as it streams (section 6).
5. Draw the JSON tree with your own views (section 7).
6. Feed the person's input back as state (section 8), and run only the actions you allow (section 9).

genui does steps 3, 4 and the parsing in 5. Everything with an effect (drawing, state, actions) stays in your app.

## 2. Choose how the model delivers UI

| Shape | What the model writes | Good for | Cost |
| --- | --- | --- | --- |
| Whole reply | Only OpenUI Lang (OpenUI's default prompt) | Apps where every reply is a screen | No prose replies at all |
| Fenced block in a chat reply | Prose, plus one ` ```openui-lang ` fence when a card helps | Chat apps (recommended) | The prompt grows every request; you must extract the fence (section 5) |
| Tool call | A tool whose argument is the program | Models that are good at tools; you get a clean rejection path | Needs tool calling; one round trip per card |

The fence and the tool call can share one renderer. With a tool, render with `is_final` true and return the error messages as the tool's error (section 10), so the model can fix its program.

The default prompt preamble tells the model its entire response must be OpenUI Lang. For a chat app, set `fence`, and write your own `preamble` (section 4).

## 3. Write the component library

The library is OpenUI's JSON format: `root`, `components` with signatures (for the prompt), and `schema.$defs` (for validation). One file drives both, so they cannot drift apart.

Rules that save time:

- **Keep the set small.** Every component costs prompt tokens on every request, and every component is a view you must draw safely. Four to a dozen is plenty for cards.
- **Arguments are positional.** A call maps arguments to props in the key order of the component's `properties`. Keep `signature` in the same order, and never re-encode the spec with a JSON library that sorts keys (Rust: `serde_json` with `preserve_order`).
- **List the components in `schema.properties`.** Without it every `$defs` entry is a component, helper definitions included (`Node`, `ActionExpression` below).
- **Controls take `$binding<T>`.** A prop printed `value: $binding<number>` in the signature is bindable: a `$name` argument there stays a binding (`{"$binding": "$name"}`) that your view reads and writes. Type the prop's schema with the value's type.
- **Actions take `ActionExpression`.** A prop whose schema is `{"$ref": "#/$defs/ActionExpression"}` accepts `@ToAssistant(...)`, `Action([...])` and the other steps, which come back as data.
- **Mind the loose checks.** `"type": "integer"` accepts 1.5, and `enum` is checked only on a final render ([library spec](https://whit3rabbit.github.io/genui/api.html#1-the-library-spec)).

The library every recipe below uses, `library.json`:

```json
{
  "root": "Card",
  "components": {
    "Card": { "signature": "Card(title: string, children: (Text | Slider | Button)[])", "description": "The card. Always the root." },
    "Text": { "signature": "Text(text: string)" },
    "Slider": { "signature": "Slider(label: string, value: $binding<number>, min: number, max: number)" },
    "Button": { "signature": "Button(label: string, action: ActionExpression)" }
  },
  "schema": {
    "properties": {
      "Card": { "$ref": "#/$defs/Card" },
      "Text": { "$ref": "#/$defs/Text" },
      "Slider": { "$ref": "#/$defs/Slider" },
      "Button": { "$ref": "#/$defs/Button" }
    },
    "$defs": {
      "Card": {
        "type": "object",
        "properties": {
          "title": { "type": "string" },
          "children": { "type": "array", "items": { "$ref": "#/$defs/Node" } }
        },
        "required": ["title", "children"]
      },
      "Node": { "anyOf": [{ "$ref": "#/$defs/Text" }, { "$ref": "#/$defs/Slider" }, { "$ref": "#/$defs/Button" }] },
      "Text": { "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] },
      "Slider": {
        "type": "object",
        "properties": {
          "label": { "type": "string" },
          "value": { "type": "number" },
          "min": { "type": "number" },
          "max": { "type": "number" }
        },
        "required": ["label", "value", "min", "max"]
      },
      "Button": {
        "type": "object",
        "properties": { "label": { "type": "string" }, "action": { "$ref": "#/$defs/ActionExpression" } },
        "required": ["label", "action"]
      },
      "ActionExpression": {}
    }
  }
}
```

A larger example is [the conformance library](../crates/genui-lang/tests/fixtures/1.0/library.json).

## 4. Generate the system prompt

Generate it once at startup from the spec and append it to your own system prompt. The options that matter for a chat app:

| Option | Set it to | Why |
| --- | --- | --- |
| `toolCalls` | `false`, unless you run tools for the model | On, the prompt teaches `Query`, `Mutation` and `@Run`, which only mean something if your app executes tools |
| `bindings` | `true` if you have controls | Teaches `$variables`, `@Set`, `@Reset` and the built-in functions |
| `builtinActions` | The steps your app runs, such as `["ToAssistant", "Set", "Reset"]` | The prompt then never teaches a step you would ignore. Keep it equal to your dispatcher (section 9) |
| `preamble` | Your own first paragraph | Without `fence`, the default says the entire reply must be OpenUI Lang. Say when to draw a card, and name the same fence as `fence` |
| `fence` | The info string you draw, such as `"ui"` | OpenUI's text is for a reply that is only a program and says `root` is the first line. Small models follow that and leave the fence out, so the card shows as code. Also give `examples` a whole reply with its fence, next to one that needs no card |
| `examples` | One or two programs for your library | Models copy them. Each must render with no errors (section 12). To see whether they help, score your model with and without them ([local model evaluation](https://whit3rabbit.github.io/genui/python.html#7-measuring-a-local-model)) |
| `additionalRules` | Short rules of your own | For example "at most one fence per reply" |
| `actions` | A step that works differently in your app, such as `{"ToAssistant": {"signature": "ToAssistant(message: string)", "description": "Fills the message box; the person decides whether to send it"}}` | OpenUI's text says `@ToAssistant` sends the message and can carry hidden context. Leave the step out of `builtinActions` too, and your line replaces that text instead of contradicting it. This replaces the spec's own `actions`, so repeat any you need |

See the [prompt options](https://whit3rabbit.github.io/genui/api.html#5-prompt-options) and [schema/prompt-options.schema.json](https://whit3rabbit.github.io/genui/schema/prompt-options.schema.json).

Measure the prompt with your model's tokenizer, not by bytes. The four-component library above gives about 7 KB of prompt text. A card prompt is paid on every request, so an app that only sometimes wants cards can put it behind a setting.

## 5. Find the program in the reply

With the fence shape, take the body of the first ` ```openui-lang ` fence yourself and pass only that to genui. genui does extract fences, but once one fenced block looks like a program it joins every fenced block, whatever the tag (only `openui-js` is skipped). A reply that also shows the person some Python could end up mixed in.

The reply every recipe below uses, `reply.txt`:

````markdown
Here is a quick calculator.

```openui-lang
root = Card("Tip", [bill, tip, ask])
$bill = 40
bill = Slider("Bill", $bill, 0, 200)
tip = Text("Tip at 18%: " + @Round($bill * 0.18, 2))
ask = Button("Explain", @ToAssistant("Explain an 18% tip on " + $bill))
```

Drag the slider to try other amounts.
````

While the reply streams, the fence may still be open, so take everything after the opening line. A closing fence that has only half arrived can show up as a stray last line for one frame. That is one reason to ignore errors until the reply ends.

Show the prose around the fence as normal chat. Draw the card where the fence was.

## 6. Render while streaming, then keep a stream

Each render re-parses the whole text, so there is nothing to gain from feeding genui only the new bytes:

1. **While the reply streams**, render the fence body so far with the one-shot render and `is_final` false. Draw `root` when it is not null. Ignore `errors` for now.
2. **When the reply ends**, create a stream, push the full fence body, and `finish`. Keep that stream with the message: it holds the person's input.
3. **When the person changes a control**, `set_state` the bound name and `finish` again. Calling `finish` more than once is fine. Do not use `render` after the reply has ended: it renders as non-final and hides the last statement's errors.

A `push` after `finish` starts a new reply and clears all state, so use one stream per card, not one per conversation.

## 7. Draw the tree

A render returns `{root, errors, unresolved, orphans, incomplete, diagnostics, state}`. `root` is a tree of `{type, props}` nodes (the JSON shapes are in the [render result](https://whit3rabbit.github.io/genui/api.html#2-the-render-result)). Map each `type` to one of your views:

- **Draw a closed set.** Look `type` up in your own table and skip anything else. Do not build views by name.
- **Check every prop again.** genui checks props against your schema, but the summary has no type tags, and the state your app writes is not validated. Treat a wrong-typed prop as missing.
- **Cap what you draw.** Count nodes, depth, table rows and string lengths. genui's limits stop runaway work, not a card that is merely too big to use.
- **Draw text as text.** Never interpret model strings as HTML, Markdown or script. A card that can run script is no longer a card.
- **Read bound props from `state`.** A prop `{"$binding": "$bill"}` means "the value of `$bill`", which is in the result's `state` object. Writing it goes through `set_state` (section 8).
- **Hold the last good frame.** While streaming, `root` can be null or briefly smaller. Keep showing the previous tree until a new non-null one arrives.

## 8. State

Your app owns the person's input. genui keeps it only inside a stream:

- **Names include the `$`.** Accept only `$` followed by ASCII letters, digits and `_` (the C ABI enforces this; `Stream::set_state` in Rust does not).
- **Values are not validated.** Clamp a slider to its range, check a picker value against its options, and so on, before you write it.
- **Saved messages.** To show an old card with the person's input, create a stream, push the saved fence body, `set_state` each saved value, then `finish`. The one-shot render cannot carry user state.
- **Reset.** There is no "unset". To reset, render the program without user state and write its defaults back.

## 9. Actions

A button's action arrives as `{"actions": [{"action": "<name>", "args": [...]}]}`. You can run the steps yourself, or hand the click to genui's runtime ([runtime reference](https://whit3rabbit.github.io/genui/api.html#61-the-runtime)): `dispatch` with the action's JSON pointer runs `@Set`, `@Reset` and `@Run` in order against the stream's state, returns `@ToAssistant`, `@OpenUrl` and custom actions as events, and returns tool calls for `Query` and `Mutation` that your app makes and answers with `tool_result`. Either way genui makes no call and opens nothing: the policy below is still yours, applied to the events and tool calls. Allow a short list and ignore the rest:

| Step | Suggested policy |
| --- | --- |
| `ToAssistant(message, context?)` | Put `message` in the message box as a draft the person reads and sends, rather than sending it for them. `context` is hidden data from the model: show it, or drop it |
| `Set($name, value)`, `Reset($a, ...)` | Local card state. Validate the value as in section 8 |
| `OpenUrl(url)` | Only if your app opens links: allow `https` only, show the URL, and ask first |
| `Run(ref)` | Only with `toolCalls` on and a tool runner of your own. It means "execute this tool". With the runtime, it arrives as a `ToolCall`: run only tools you registered, and answer an unknown one with `tool-not-found:` |
| Custom actions (library `actions`) | Whatever you define. Each one is an effect you own |

Keep the prompt's `builtinActions` equal to the steps you run. A step you drop silently still teaches the model a button that does nothing.

## 10. Errors

Match on `code`, never on `message`. Show neither `message` nor `hint` to the person: both are written for the model.

- **While streaming**, ignore errors. Only the final render's errors mean anything.
- **Fence shape.** On a final render with errors but a non-null `root`, draw what rendered (genui leaves out components that failed). With a null `root`, show the source as code, or nothing.
- **Tool-call shape.** Return the errors to the model as the tool's error, one `code` and `message` per line, so it can fix the program in the same turn.
- **Typical codes.** `unknown-component` (not in your library), `type-mismatch` (an argument does not fit its prop; a component whose required prop failed is dropped, never silently), `missing-required`, `parse-failed`.
- **Also check** `orphans` (statements nothing references; they do not render), `unresolved` (names never defined) and `incomplete` (the text ended mid-statement).

All codes are listed in the [error reference](https://whit3rabbit.github.io/genui/api.html#3-errors).

## 11. Limits and threads

- Every input is bounded (512 KiB of program, 200,000 evaluation steps, and the other [evaluation limits](https://whit3rabbit.github.io/genui/architecture.html#limits-and-the-evaluation-budget)). Each limit reports an error; nothing hangs.
- A library is safe to share across threads. A stream is used by one thread or task at a time.
- The WebAssembly build is many times slower than native, and the step budget counts work, not time. In a browser, run genui in a Worker you can terminate ([Web Workers](https://whit3rabbit.github.io/genui/typescript.html#in-a-web-worker-recommended-for-long-replies)).
- The library spec is parsed once. Keep the loaded library for the life of the app.

## 12. Test checklist

Most of these are one-line tests. Write them in your own suite:

- The library loads, and the prompt names every component.
- Each prompt example renders on a final render with no errors and no orphans.
- A card with a bound control renders the control (the binding fits a typed slot).
- The prompt does not mention a step your dispatcher ignores (`builtinActions` and the dispatcher agree).
- An unknown component, a script string and an oversized table are skipped, kept as text, and capped by your renderer.
- A partial reply (cut at any byte) renders without crashing.
- `set_state`, then `finish`, changes the dependent text: the round trip your controls depend on.

## 13. Recipes

Each recipe loads `library.json` (section 3) and reads `reply.txt` (section 5) from the working directory, then does the same five things:

1. Loads the library.
2. Generates the prompt section, teaching only `@ToAssistant`, `@Set` and `@Reset`.
3. Renders the fence as the reply streams, here simulated 16 bytes at a time.
4. Keeps a stream, and applies the person moving the slider to 100.
5. Reads the button's action as data and handles only `@ToAssistant`.

Expected output: the text `Tip at 18%: 18`, the slider bound to `$bill`, and a draft `Explain an 18% tip on 100`.

### Rust

Install: `cargo add genui-lang` and `cargo add serde_json --features preserve_order`. More: [Rust](https://whit3rabbit.github.io/genui/rust.html).

```rust
use genui_lang::{system_prompt, Library, NoHost, Stream, Value};
use serde_json::json;

/// The body of the first ```openui-lang fence, open or closed. None until one starts.
fn card_source(reply: &str) -> Option<String> {
    let mut lines = reply.lines();
    lines.by_ref().find(|l| l.trim_start().starts_with("```openui-lang"))?;
    let body: Vec<&str> = lines.take_while(|l| l.trim() != "```").collect();
    Some(body.join("\n"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Load once. Keep the JSON too: the prompt reads the spec, not the Library.
    let spec_text = std::fs::read_to_string("library.json")?;
    let lib = Library::from_json(&spec_text)?;
    let spec: serde_json::Value = serde_json::from_str(&spec_text)?;

    // 2. The prompt section, appended to your own system prompt.
    let prompt = system_prompt(
        &spec,
        &json!({
            "toolCalls": false,
            "bindings": true,
            "builtinActions": ["ToAssistant", "Set", "Reset"],
            "fence": "openui-lang",
            "preamble": "When a small interactive card helps, put it in one ```openui-lang fence."
        }),
    )?;
    assert!(!prompt.contains("OpenUrl"));

    // 3. While the reply streams, render the fence body so far (not final).
    let reply = std::fs::read_to_string("reply.txt")?;
    for end in (0..=reply.len()).step_by(16) {
        let Some(src) = reply.get(..end).and_then(card_source) else { continue };
        let (frame, _) = genui_lang::render(&src, &lib, false, &NoHost);
        let _ = frame.root; // draw it; ignore errors while streaming
    }
    // When the reply ends, keep one Stream per card: it holds the person's input.
    let src = card_source(&reply).expect("the reply has a card");
    let mut stream = Stream::new();
    stream.push(&src);
    let done = stream.finish(&lib, &NoHost);
    assert!(done.errors.is_empty(), "{:?}", done.errors);

    // 4. The person drags the slider: write the bound name, then finish again.
    stream.set_state("$bill", Value::from_json(&json!(100)));
    let again = stream.finish(&lib, &NoHost);
    let kids = &again.root["props"]["children"];
    println!("{}", kids[1]["props"]["text"]);
    println!("{}", kids[0]["props"]["value"]);

    // 5. A click: the action is data. Run only what you allow.
    for step in kids[2]["props"]["action"]["actions"].as_array().unwrap() {
        match step["action"].as_str() {
            Some("ToAssistant") => println!("draft: {}", step["args"][0]),
            _ => {} // OpenUrl, Run, custom: ignored here
        }
    }
    Ok(())
}
```

`reply.get(..end)` skips cuts inside a multi-byte character. A real stream's chunks are whole strings, so it needs no such check. For a Tauri app, run this in the backend and send the JSON to the webview ([Tauri integration](https://whit3rabbit.github.io/genui/rust.html#14-tauri-v2)).

### Swift

Install: build the xcframework from a checkout and add `bindings/swift` as a path dependency. More: [Swift](https://whit3rabbit.github.io/genui/swift.html), including a SwiftUI renderer.

```swift
import Foundation
import Genui

/// The body of the first ```openui-lang fence, open or closed. Nil until one starts.
func cardSource(_ reply: String) -> String? {
    let lines = reply.split(separator: "\n", omittingEmptySubsequences: false)
    guard let start = lines.firstIndex(where: { $0.trimmingCharacters(in: .whitespaces).hasPrefix("```openui-lang") })
    else { return nil }
    let body = lines[(start + 1)...].prefix { $0.trimmingCharacters(in: .whitespaces) != "```" }
    return body.joined(separator: "\n")
}

// 1. Load once; GenuiLibrary is safe to share across threads.
let lib = try GenuiLibrary(specJSON: String(contentsOfFile: "library.json", encoding: .utf8))

// 2. The prompt section, appended to your own system prompt.
let prompt = try lib.prompt(optionsJSON: """
    {"toolCalls": false, "bindings": true, "builtinActions": ["ToAssistant", "Set", "Reset"],
     "fence": "openui-lang",
     "preamble": "When a small interactive card helps, put it in one ```openui-lang fence."}
    """)
precondition(!prompt.contains("OpenUrl"))

// 3. While the reply streams, render the fence body so far (not final).
let reply = try String(contentsOfFile: "reply.txt", encoding: .utf8)
for end in stride(from: 0, through: reply.count, by: 16) {
    guard let src = cardSource(String(reply.prefix(end))) else { continue }
    _ = try lib.render(src, isFinal: false).root   // draw it; ignore errors while streaming
}
// When the reply ends, keep one stream per card: it holds the person's input.
let stream = try lib.makeStream()
try stream.push(cardSource(reply)!)
let done = try stream.finish()
precondition(done.errors.isEmpty, "\(done.errors)")

// 4. The person drags the slider: write the bound name, then finish again.
try stream.setState("$bill", valueJSON: "100")
let kids: [JSONValue]
if case .array(let a)? = try stream.finish().root.component?.props["children"] { kids = a } else { kids = [] }
print(kids[1].component!.props["text"]!)
print(kids[0].component!.props["value"]!.binding!)

// 5. A click: the action is data. Run only what you allow.
for step in kids[2].component!.props["action"]!.actionSteps ?? [] {
    switch step.action {
    case "ToAssistant": if case .string(let m)? = step.args.first { print("draft:", m) }
    default: break  // OpenUrl, Run, custom: ignored here
    }
}
```

The force unwraps keep the recipe short. A real renderer treats each missing or wrong-typed prop as "skip this node" (section 7). `GenuiStream` is not `Sendable`: keep each one on one actor ([SwiftUI renderer](https://whit3rabbit.github.io/genui/swift.html#4-a-swiftui-renderer)).

### TypeScript

Install: build the WebAssembly module from a checkout and `npm install` the package by path. Node 22.18 or later runs this file directly. More: [TypeScript](https://whit3rabbit.github.io/genui/typescript.html), including browsers, Workers and a React renderer.

```ts
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { loadGenui, isComponent, isAction, isBinding, type Json } from "genui";

/** The body of the first ```openui-lang fence, open or closed. Null until one starts. */
function cardSource(reply: string): string | null {
  const lines = reply.split("\n");
  const start = lines.findIndex((l) => l.trimStart().startsWith("```openui-lang"));
  if (start < 0) return null;
  const end = lines.findIndex((l, i) => i > start && l.trim() === "```");
  return lines.slice(start + 1, end < 0 ? undefined : end).join("\n");
}

const require = createRequire(import.meta.url);
const genui = await loadGenui(await readFile(require.resolve("genui/genui_ffi.wasm")));

// 1. Load once. Free it when the app is done with it.
const lib = genui.library(await readFile("library.json", "utf8"));

// 2. The prompt section, appended to your own system prompt.
const prompt = lib.prompt({
  toolCalls: false,
  bindings: true,
  builtinActions: ["ToAssistant", "Set", "Reset"],
  fence: "openui-lang",
  preamble: "When a small interactive card helps, put it in one ```openui-lang fence.",
});
if (prompt.includes("OpenUrl")) throw new Error("prompt teaches OpenUrl");

// 3. While the reply streams, render the fence body so far (not final).
const reply = await readFile("reply.txt", "utf8");
for (let end = 0; end <= reply.length; end += 16) {
  const src = cardSource(reply.slice(0, end));
  if (src !== null) void lib.render(src, false).root; // draw it; ignore errors while streaming
}
// When the reply ends, keep one stream per card: it holds the person's input.
const stream = lib.stream();
try {
  stream.push(cardSource(reply)!);
  const done = stream.finish();
  if (done.errors.length) throw new Error(JSON.stringify(done.errors));

  // 4. The person drags the slider: write the bound name, then finish again.
  stream.setState("$bill", 100);
  const root = stream.finish().root;
  const kids = isComponent(root) ? (root.props.children as Json[]) : [];
  const [slider, tip, ask] = kids.map((k) => (isComponent(k) ? k.props : {}));
  console.log(tip.text);
  console.log(isBinding(slider.value) ? slider.value.$binding : null);

  // 5. A click: the action is data. Run only what you allow.
  const action = ask.action;
  for (const step of isAction(action) ? action.actions : []) {
    const s = step as { action: string; args: Json[] };
    if (s.action === "ToAssistant") console.log("draft:", s.args[0]);
    // OpenUrl, Run, custom: ignored here
  }
} finally {
  stream.free();
  lib.free();
}
```

To type-check it with `tsc`, use `lib: ["es2022", "dom", "esnext.disposable"]` and `allowImportingTsExtensions`. The package's own types need `dom` (`WebAssembly`, `BufferSource`), even in a Node project with `@types/node`.

### C

Install: `cargo build --release -p genui-ffi --lib` gives `target/release/libgenui_ffi.a`. The header is [`crates/genui-ffi/include/genui.h`](../crates/genui-ffi/include/genui.h). More: [C ABI reference](https://whit3rabbit.github.io/genui/api.html#6-c-abi-reference).

```c
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "genui.h"

/* Every call returns GENUI_OK or an error code; the message is per thread. */
static int ok(int rc, const char *what) {
    if (rc == GENUI_OK) return 1;
    char msg[512];
    genui_last_error(msg, sizeof msg);
    fprintf(stderr, "%s failed (%d): %s\n", what, rc, msg);
    return 0;
}

/* The body of the first ```openui-lang fence, open or closed, as a new string the caller
 * frees. NULL until one starts. */
static char *card_source(const char *reply) {
    const char *open = strstr(reply, "```openui-lang");
    if (!open) return NULL;
    const char *body = strchr(open, '\n');
    if (!body) return calloc(1, 1);
    body++;
    const char *close = strstr(body, "\n```");
    size_t n = close ? (size_t)(close - body) : strlen(body);
    char *out = malloc(n + 1);
    if (!out) return NULL;
    memcpy(out, body, n);
    out[n] = '\0';
    return out;
}

static char *slurp(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    rewind(f);
    char *s = malloc((size_t)n + 1);
    if (s && fread(s, 1, (size_t)n, f) != (size_t)n) { free(s); s = NULL; }
    if (s) s[n] = '\0';
    fclose(f);
    return s;
}

int main(void) {
    if (genui_abi_version() != GENUI_ABI_VERSION) return 1;
    char *spec = slurp("library.json"), *reply = slurp("reply.txt");
    if (!spec || !reply) return 1;

    /* 1. Load once. */
    GenuiLibrary *lib = NULL;
    if (!ok(genui_library_new(spec, &lib), "library")) return 1;

    /* 2. The prompt section, appended to your own system prompt. */
    char *prompt = NULL;
    if (!ok(genui_prompt(lib, "{\"toolCalls\": false, \"bindings\": true,"
                              " \"builtinActions\": [\"ToAssistant\", \"Set\", \"Reset\"],"
                              " \"fence\": \"openui-lang\"}",
                         &prompt), "prompt")) return 1;
    printf("prompt: %zu bytes, OpenUrl %s\n", strlen(prompt), strstr(prompt, "OpenUrl") ? "taught" : "absent");
    genui_string_free(prompt);

    /* 3. While the reply streams, render the fence body so far (not final). */
    size_t len = strlen(reply);
    for (size_t end = 0; end <= len; end += 16) {
        char saved = reply[end];
        reply[end] = '\0';
        char *src = card_source(reply), *frame = NULL;
        reply[end] = saved;
        if (src && ok(genui_render(lib, src, false, &frame), "render")) {
            genui_string_free(frame); /* parse with your JSON library and draw .root */
        }
        free(src);
    }

    /* When the reply ends, keep one stream per card: it holds the person's input. */
    char *src = card_source(reply), *out = NULL;
    GenuiStream *stream = NULL;
    if (!src || !ok(genui_stream_new(lib, &stream), "stream")) return 1;
    if (!ok(genui_stream_push(stream, (const uint8_t *)src, strlen(src)), "push")) return 1;
    if (!ok(genui_stream_finish(stream, &out), "finish")) return 1;
    genui_string_free(out);

    /* 4. The person drags the slider: write the bound name, then finish again. */
    if (!ok(genui_stream_set_state(stream, "$bill", "100"), "set_state")) return 1;
    if (!ok(genui_stream_finish(stream, &out), "finish")) return 1;
    printf("%s\n", out); /* 5. actions arrive in this JSON as data */
    genui_string_free(out);

    genui_stream_free(stream);
    genui_library_free(lib);
    free(src);
    free(spec);
    free(reply);
    return 0;
}
```

Build it on macOS with:

```bash
cc -std=c11 -Wall -Wextra -Werror -I crates/genui-ffi/include -o recipe recipe.c \
  target/release/libgenui_ffi.a -lc -lm
```

On Linux, add `-lgcc_s -lutil -lrt -lpthread -ldl` (`crates/genui-ffi/tests/c_smoke.rs` has the exact list). Every string genui returns is freed with `genui_string_free`, and nothing else frees it. C has no JSON parser, so step 5 prints the result. Parse it with any JSON library and dispatch steps as the other recipes do.

### Other languages

Python, Go and Kotlin have their own bindings ([Python](https://whit3rabbit.github.io/genui/python.html), [Go](https://whit3rabbit.github.io/genui/go.html), [Kotlin](https://whit3rabbit.github.io/genui/kotlin.html)). Anything else with a C FFI (C#, Java's FFM, Zig) can call `genui.h` the same way as the C recipe: JSON strings in, JSON strings out, a per-thread last error, and `genui_string_free` for every returned string. A host that can load WebAssembly but not native code can drive `genui_ffi.wasm` directly ([WebAssembly](https://whit3rabbit.github.io/genui/wasm.html)). The routes without a binding here are not tested in this repository.
