# JSX pages

A library can ask for its pages in a second format: Markdown with JSX-like tags and a little JavaScript, the style ChatGPT's Intelligent UI is reported to use.

```
A quick price check.

{@body const [seats, setSeats] = useState(8)}
{@body const price = seats * 29}

<box border padding={3} gap={2}>
  <text>Seats: {seats}</text>
  <slider min={1} max={50} value={seats} onChange={setSeats} />
  <title size="xl">${price}/mo</title>
</box>
```

**This is not ChatGPT's format, and nothing certifies it.** OpenAI has published no syntax, schema or API for Intelligent UI. genui follows what others worked out from its output, which can change at any time. Use it for a model that writes JSX better than OpenUI Lang, or to read replies in that style with your own components.

**genui runs no JavaScript.** It parses the subset below into the same statements an OpenUI Lang page has, and evaluates those under the same limits. Whatever has no exact equivalent is refused, with an entry in `diagnostics`: that element is missing, and the rest of the page renders.

## Turn it on

Add one key to the library spec:

```json
{ "format": "jsx", "root": "Col", "components": { }, "schema": { } }
```

Every call that takes the library follows it: the prompt, rendering, streaming, clicks, and the repair request. There is no new function in the C ABI or a binding, the render result has the same shape, and your renderer does not change. The value is `"openui"` (the default) or `"jsx"`; anything else fails to load. genui never guesses the format from the text.

In the prompt, signatures become tags: `Title(text: string, size?: "sm" | "md")` is listed as `<Title size?="sm|md">text</Title>`. OpenUI Lang code inside a description or group note (`$state`, `@ToAssistant(...)`, `Icon("clock")`) is left out, with the sentence it is in if need be. With the Intelligent UI spec the prompt is 12 KB, against 26 KB for OpenUI Lang, which lists 59 functions too.

Not available with this format: `Query` and `Mutation` (the prompt options `tools`, `toolCalls`, `editMode` and `fence` are errors; `inlineMode`, `toolExamples` and `builtinFunctions` have no effect), the library's own functions, and `genui_merge`. A repair request asks for the whole page again, so the answer replaces the old text.

## What is read

| Written | Becomes |
| --- | --- |
| Prose | `Markdown`, or `Text` if the library has no `Markdown` |
| `<radio-group>`, `<RadioGroup>` | The component of that name; case, `-` and `_` do not matter |
| `{@body const [x, setX] = useState(1)}` (also `DIL.useState`) | The state `$x` |
| `{@body const y = x * 2}`, `useMemo(() => ...)` | A value that follows the state |
| `{@body const f = a => ...}`, `function f(a) {...}` | Copied in wherever it is called. May use `const`, `if` and `return`. No recursion |
| `value={x} onChange={setX}` or `onChange={e => setX(e.target.value)}` | A two-way binding. `value={x}` alone shows the value and cannot change it |
| `onClick={() => { setX(x + 1); f(x) }}`, `onClick={f}` | `Set` steps, in order |
| `GenUI.issueNewTurn(text)`, `GenUI.openUrl(url)`, `GenUI.yourAction(...)`, `action("yourAction", ...)` | `ToAssistant`, `OpenUrl`, and the actions in your spec |
| `<form onSubmit={...}>` with `<button type="submit">` | The handler runs on that button |
| `{#each list as item, i}...{:else}...{/each}`, `list.map(x => <text>{x}</text>)` | One element per item |
| `{#if a}...{:else if b}...{:else}...{/if}`, `a ? <x/> : <y/>`, `a && <x/>` | The branch that holds |

Text between the tags goes to the prop meant for it: `text`, `label`, `title` or `content`, or else the first required string. Tags go to `children`, or else the first required list. A page whose only top-level element is the library's root is that element; otherwise the root component wraps everything. A code fence around the whole reply is ignored.

**Expressions:** arithmetic with `**`, comparison, `&&`, `||`, `??`, `!`, `? :`, `?.`, template strings, array and object literals with spread and computed keys, destructuring, and arrow functions as callbacks.

- `Math`: `abs ceil floor hypot log10 max min pow round sign sqrt trunc`, `PI`, `E`.
- Arrays: `length at concat every fill filter find findIndex flat flatMap includes indexOf join keys map reduce reverse slice some sort toReversed toSorted`, `Array(n)`, `Array.from`.
- Strings: `length at charAt concat endsWith includes indexOf localeCompare padEnd padStart repeat replace replaceAll slice split startsWith toLowerCase toUpperCase trim trimEnd`. `replace` takes a string, not a pattern.
- Numbers: `toFixed`, `toString`, `toLocaleString` (`"en-US"` or no locale; `style`, `currency`, `minimumFractionDigits`, `maximumFractionDigits`).
- `Object.keys`, `values`, `entries`; `Number`, `String`, `Boolean`, `parseInt`, `parseFloat`.

**Refused:** `useEffect`, `useRef`, loops with `for` or `while`, assignment, `new`, `class`, `async`, `Date`, `Math.random`, regular expressions, `fetch`, timers, `window`, `document`, `{@html}`, `{#await}`, `{...props}` on a tag, an `onChange` that does anything but store the value, and `{@body}` inside a tag or block.

## Diagnostics

| `code` | `severity` | Meaning |
| --- | --- | --- |
| `unsupported-syntax` | `error` | Not in the subset, or not well formed. The element, or the `{@body}` statement, is missing |
| `unknown-prop` | `warning` | The component has no such prop (`className`). It is ignored |
| `unknown-prop` | `error` | An event the component does not have: the user would see a dead button |

Unknown tags and wrong prop types are in `errors`, with the codes OpenUI Lang pages give. `genui_repair_prompt` covers both lists. While the reply streams, what is unfinished is not reported.

## Where it differs from JavaScript

20,000 random expressions were compared with Node (2026-12-18), leaving out results with `NaN`, `Infinity` or half an emoji. The first two rows below are why those were left out.

| JavaScript | genui |
| --- | --- |
| `NaN`, `1 / 0` | 0, as in OpenUI Lang |
| `"😀".split("")`, `"😀"[0]` | Never half a character: `split` keeps the emoji whole, and cutting one gives `�` |
| `{a: 1} === {a: 1}` is false | True: objects and lists are equal when their content is |
| `null` and `undefined` | One value. It shows as no text, also in a template string |
| `null.x` throws | null |
| `localeCompare` | An approximation, the same as `@Sort` uses |
| A method on the wrong type throws | null, and a `runtime-error` in `errors` |

A click follows React's rule: every read sees the values of the render that was clicked, also after a setter ran. `setX(x => x + 1)` sees the latest value.

A value shown in prose becomes part of the Markdown: `{name}` with `*` in it can turn bold. Inside a tag that takes plain text it stays text.

## Limits

The source size, the evaluation budget, and the array and string limits are the ones every page has ([Architecture](https://whit3rabbit.github.io/genui/architecture.html)). In addition: 96 levels of nesting, 512 operators in one chain, 128 levels once functions are copied in, 64 statements in a function body, and 200,000 copied nodes in total. Passing one gives `limit-exceeded` or `unsupported-syntax`, never a partial value.
