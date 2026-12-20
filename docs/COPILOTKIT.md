# genui in CopilotKit and OpenIntelligentUI

`genui/copilotkit` connects genui to [CopilotKit](https://github.com/CopilotKit/CopilotKit) v2 as a frontend tool. The model calls `renderGenui({ program })`, the program draws while the arguments stream, and clicks go back to the agent as user messages. No model-written HTML or JavaScript runs.

Tested on 2026-12-18 with `@copilotkit/react-core` 1.55.2-next.1 inside [OpenIntelligentUI](https://github.com/CopilotKit/OpenIntelligentUI) at `a8bb8e3`: vitest with the real provider and chat, a production `next build`, and a browser session against a scripted agent. **Not tested:** a live model, so how well a model writes programs through this tool is unknown. CopilotKit's v2 API is a prerelease here; check the recipe again when you upgrade.

Related docs:
- [TypeScript](https://whit3rabbit.github.io/genui/typescript.html): the wrapper, loading the module, Content Security Policy.
- [Integration guide](https://whit3rabbit.github.io/genui/integrating.html): choosing a library, prompts, actions, errors.
- [API reference](https://whit3rabbit.github.io/genui/api.html): JSON shapes, error codes, action semantics.

## 1. How it fits

| CopilotKit | genui |
| --- | --- |
| `useAgentContext` | `agentContext(lib)`: the language and your components, for the model |
| Tool `render`, called for every argument delta | `GenuiReply.update(program, complete)` |
| Tool `handler`, called once the run that made the call ends | `checkProgram(lib, program)`: `"UI generated"`, or the errors to repair |
| A message to the agent | `host.sendPrompt(text)`, from `@ToAssistant` |

`genui/copilotkit` imports neither React nor CopilotKit, so genui keeps no dependencies. `GenuiReply` is a store for React's `useSyncExternalStore`; the components that draw it are yours (section 3).

| Export | Purpose |
| --- | --- |
| `GENUI_TOOL_NAME` | `"renderGenui"`. One string argument, `program` |
| `agentContext(lib, options?)` | `{ description, value }` for `useAgentContext`. `options` are the [prompt options](https://whit3rabbit.github.io/genui/api.html) |
| `checkProgram(lib, program)` | The handler's answer. Errors are JSON with an `instruction`, at most 20 errors, and the undefined names |
| `GenuiReply(lib, host)` | One tool call on screen: `update`, `subscribe`, `getSnapshot`, `dispatch`, `setState`, `setField`, `invalidate`, `free` |
| `promptText(event)` | A `continue_conversation` event as message text. `GenuiReply` already calls it |

## 2. Install (Next.js)

1. Build the module and copy it where the page can fetch it:

   ```bash
   (cd ../genui/bindings/typescript && npm run build:wasm)
   cp ../genui/bindings/typescript/genui_ffi.wasm public/
   ```

2. Add genui to `package.json` as a **copied** dependency, `"genui": "file:../genui/bindings/typescript"`, and install. With pnpm's `link:`, `next build` (Turbopack) could not resolve `genui/copilotkit`, because the symlink leaves the project root. A copy does not follow changes: after updating genui, reinstall and copy the `.wasm` file again. They must come from the same build.
3. The package ships TypeScript. Set `transpilePackages: ["genui"]` in `next.config.ts` and `"allowImportingTsExtensions": true` in `tsconfig.json` (without it, TS5097).
4. If the page has a Content Security Policy, `script-src` needs `'wasm-unsafe-eval'` ([Content Security Policy](https://whit3rabbit.github.io/genui/typescript.html#9-content-security-policy)). OpenIntelligentUI's page has none.

## 3. The React recipe

This is the file that ran, unchanged. It belongs in your app: replace the components and the styling with your own.

Four things in it are easy to get wrong:
- **`render` must be a module-level component.** A new function on each render remounts every reply and drops its state.
- **A `GenuiReply` is created in an effect and freed in its cleanup**, because it owns WebAssembly memory. StrictMode runs the pair twice.
- **A bound input inside a form sets both the `$variable` and the field.** A form's event carries its fields, not the `$variables`.
- **`Node` carries the JSON Pointer of what it draws.** `dispatch` finds the action by it.

`genui/index.tsx`:

```tsx
"use client";

import { useEffect, useState, useSyncExternalStore } from "react";
import { useAgentContext, useFrontendTool } from "@copilotkit/react-core/v2";
import { isBinding, isComponent, loadGenui, type Json, type Library, type LibrarySpec } from "genui";
import {
  GENUI_TOOL_NAME,
  GenuiReply,
  agentContext,
  checkProgram,
  type GenuiHost,
  type GenuiSnapshot,
} from "genui/copilotkit";
import { z } from "zod";
import { openLinkFunction, sendPromptFunction } from "@/lib/sandbox/sandbox-functions";
import spec from "./library.json";

const host: GenuiHost = {
  sendPrompt: (text) => sendPromptFunction.handler({ text }),
  openLink: (url) => openLinkFunction.handler({ url }),
  // Queries run without a click: list only tools that read.
  queries: {},
  mutations: {},
};

// One module for the page, compiled on first use. A failed load is tried again next time.
let loading: Promise<Library> | null = null;
function loadLibrary(): Promise<Library> {
  loading ??= fetch("/genui_ffi.wasm")
    .then((r) => {
      if (!r.ok) throw new Error(`genui_ffi.wasm: HTTP ${r.status}`);
      return r.arrayBuffer();
    })
    .then(loadGenui)
    .then((genui) => genui.library(spec as LibrarySpec))
    .catch((e: unknown) => {
      loading = null;
      throw e;
    });
  return loading;
}

function useLibrary(): Library | null {
  const [lib, setLib] = useState<Library | null>(null);
  useEffect(() => {
    let live = true;
    loadLibrary().then(
      (l) => live && setLib(l),
      (e: unknown) => console.error("genui failed to load:", e),
    );
    return () => {
      live = false;
    };
  }, []);
  return lib;
}

const parameters = z.object({
  program: z.string().describe("A complete openui-lang program. Only code, no markdown fence."),
});

/** Call once, inside the CopilotKit provider. */
export function useGenuiTool(): void {
  const lib = useLibrary();
  useAgentContext(
    lib ? agentContext(lib, { bindings: true }) : { description: GENUI_TOOL_NAME, value: "Loading" },
  );
  useFrontendTool(
    {
      name: GENUI_TOOL_NAME,
      description:
        "Show an interactive UI: forms, inputs, buttons, metrics. `program` is openui-lang code; " +
        "its rules and components are in the context.",
      parameters,
      available: lib !== null,
      // The answer goes back to the model, so it can repair a program with errors.
      handler: async ({ program }) => checkProgram(await loadLibrary(), program),
      // A module-level component: a new function here would remount every reply and drop its state.
      render: GenuiToolView,
    },
    [lib],
  );
}

function GenuiToolView({ args, status }: { args: { program?: string }; status: string }) {
  const lib = useLibrary();
  if (!lib) return null;
  return <Reply lib={lib} program={args.program} complete={status !== "inProgress"} />;
}

const EMPTY: GenuiSnapshot = {
  root: null,
  state: {},
  errors: [],
  queries: {},
  interactive: false,
  error: null,
};
const noSubscription = () => () => {};
const emptySnapshot = () => EMPTY;

function Reply({ lib, program, complete }: { lib: Library; program?: string; complete: boolean }) {
  const [reply, setReply] = useState<GenuiReply | null>(null);
  useEffect(() => {
    const created = new GenuiReply(lib, host);
    // The reply owns wasm memory, so an effect has to create it: StrictMode frees the first one.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setReply(created);
    return () => created.free();
  }, [lib]);
  useEffect(() => reply?.update(program, complete), [reply, program, complete]);
  const snapshot = useSyncExternalStore(
    reply?.subscribe ?? noSubscription,
    reply?.getSnapshot ?? emptySnapshot,
    emptySnapshot,
  );
  if (!reply) return null;
  return (
    <div data-testid="genui-reply" aria-busy={!snapshot.interactive}>
      <Node node={snapshot.root} at="" form={null} reply={reply} snapshot={snapshot} />
      {snapshot.error && <p role="alert">{snapshot.error}</p>}
    </div>
  );
}

interface NodeProps {
  node: Json | undefined;
  /** JSON pointer of `node` in the root: `dispatch` finds the action by it. */
  at: string;
  /** The nearest Form's name: genui files fields and events under it. */
  form: string | null;
  reply: GenuiReply;
  snapshot: GenuiSnapshot;
}

const text = (v: Json | undefined): string =>
  typeof v === "string" || typeof v === "number" ? String(v) : "";

/** Draws one node. Props are model output: they go through React as text, never as HTML, and
 * never as an href or src. */
function Node({ node, at, form, reply, snapshot }: NodeProps) {
  if (!isComponent(node ?? null)) return null;
  const { type, props: p } = node as { type: string; props: { [prop: string]: Json } };
  const children = (inForm: string | null) =>
    Array.isArray(p.children) &&
    p.children.map((child, i) => (
      <Node
        key={i}
        node={child}
        at={`${at}/props/children/${i}`}
        form={inForm}
        reply={reply}
        snapshot={snapshot}
      />
    ));
  switch (type) {
    case "Stack":
      return (
        <div className={`flex gap-3 ${p.direction === "row" ? "flex-row flex-wrap" : "flex-col"}`}>
          {children(form)}
        </div>
      );
    case "Text":
      return p.variant === "heading" ? (
        <h3 className="text-lg font-semibold">{text(p.text)}</h3>
      ) : (
        <p>{text(p.text)}</p>
      );
    case "Metric":
      return (
        <dl>
          <dt>{text(p.label)}</dt>
          <dd>{text(p.value)}</dd>
        </dl>
      );
    case "Form":
      return (
        <fieldset aria-label={text(p.name)} className="flex flex-col gap-3">
          {children(text(p.name))}
        </fieldset>
      );
    case "Input": {
      const name = text(p.name);
      const binding = isBinding(p.value ?? null) ? (p.value as { $binding: string }).$binding : null;
      const onChange = (value: string) => {
        if (binding) reply.setState(binding, value);
        // Also inside a form, where an event carries the form's fields and not the $variables.
        if (!binding || form !== null) reply.setField(form, name, value, type);
      };
      return (
        <label className="flex flex-col gap-1">
          {text(p.label)}
          <input
            name={name}
            className="rounded-md border px-3 py-2"
            disabled={!snapshot.interactive}
            {...(binding
              ? { value: text(snapshot.state[binding]) }
              : { defaultValue: text(p.value) })}
            onChange={(e) => onChange(e.target.value)}
          />
        </label>
      );
    }
    case "Button":
      return (
        <button
          type="button"
          className="self-start rounded-md border px-3 py-2 disabled:opacity-50"
          disabled={!snapshot.interactive}
          onClick={() =>
            reply.dispatch(p.action === undefined ? null : `${at}/props/action`, {
              form: form ?? undefined,
              label: text(p.label),
            })
          }
        >
          {text(p.label)}
        </button>
      );
    default:
      return null;
  }
}
```

Call `useGenuiTool()` once in a component below the CopilotKit provider.

**The host functions.** `sendPromptFunction` and `openLinkFunction` are OpenIntelligentUI's own. In another CopilotKit app, write the two yourself: `sendPrompt` adds a user message and runs the agent, and `openLink` calls `window.open(url, "_blank", "noopener,noreferrer")`. Reject when it fails (the agent is busy, for example): the reason appears in `snapshot.error`. That case was tested only with OpenIntelligentUI's functions.

`genui/library.json`:

```json
{
  "root": "Stack",
  "components": {
    "Stack": { "signature": "Stack(children: any[], direction?: \"row\" | \"column\")", "description": "Lays out children" },
    "Text": { "signature": "Text(text: string, variant?: \"body\" | \"heading\")", "description": "A run of text" },
    "Metric": { "signature": "Metric(label: string, value: number | string)", "description": "A labeled value" },
    "Form": { "signature": "Form(name: string, children: any[])", "description": "Groups its inputs: a button inside sends them" },
    "Input": { "signature": "Input(name: string, label: string, value?: $binding<string>)", "description": "A text field" },
    "Button": { "signature": "Button(label: string, action?: ActionExpression)", "description": "A button" }
  },
  "schema": {
    "properties": {
      "Stack": { "$ref": "#/$defs/Stack" },
      "Text": { "$ref": "#/$defs/Text" },
      "Metric": { "$ref": "#/$defs/Metric" },
      "Form": { "$ref": "#/$defs/Form" },
      "Input": { "$ref": "#/$defs/Input" },
      "Button": { "$ref": "#/$defs/Button" }
    },
    "$defs": {
      "Any": {
        "anyOf": [
          { "$ref": "#/$defs/Stack" }, { "$ref": "#/$defs/Text" }, { "$ref": "#/$defs/Metric" },
          { "$ref": "#/$defs/Form" }, { "$ref": "#/$defs/Input" }, { "$ref": "#/$defs/Button" }
        ]
      },
      "Stack": {
        "properties": {
          "children": { "type": "array", "items": { "$ref": "#/$defs/Any" } },
          "direction": { "type": "string", "enum": ["row", "column"] }
        },
        "required": ["children"]
      },
      "Text": {
        "properties": {
          "text": { "type": "string" },
          "variant": { "type": "string", "enum": ["body", "heading"] }
        },
        "required": ["text"]
      },
      "Metric": {
        "properties": {
          "label": { "type": "string" },
          "value": { "anyOf": [{ "type": "number" }, { "type": "string" }] }
        },
        "required": ["label", "value"]
      },
      "Form": {
        "properties": {
          "name": { "type": "string" },
          "children": { "type": "array", "items": { "$ref": "#/$defs/Any" } }
        },
        "required": ["name", "children"]
      },
      "Input": {
        "properties": {
          "name": { "type": "string" },
          "label": { "type": "string" },
          "value": { "type": "string" }
        },
        "required": ["name", "label"]
      },
      "Button": {
        "properties": {
          "label": { "type": "string" },
          "action": { "$ref": "#/$defs/ActionExpression" }
        },
        "required": ["label"]
      },
      "ActionExpression": { "type": "object" }
    }
  }
}
```

Keep `schema.properties`: without it, every entry of `$defs` becomes a component, `Any` and `ActionExpression` included.

## 4. OpenIntelligentUI

[`patches/openintelligentui.patch`](https://whit3rabbit.github.io/genui/patches/openintelligentui.patch) holds everything: the recipe above with its test, the config edits of section 2, and the agent's router. It applies to commit `a8bb8e3` and expects genui checked out next to it (`genui/` and `OpenIntelligentUI/` in one folder), because genui is not on npm.

From the `OpenIntelligentUI` folder:

```bash
git checkout a8bb8e3
git apply ../genui/docs/patches/openintelligentui.patch
(cd ../genui/bindings/typescript && npm run build:wasm)
cp ../genui/bindings/typescript/genui_ffi.wasm apps/app/public/
pnpm install --no-frozen-lockfile
```

- **The `.wasm` file and the lockfile are not in the patch.** The module must match your genui build, and `pnpm install` updates the lockfile. Commit both if you keep the change.
- **Their Docker build and CI need more work (not tested).** Both see only the OpenIntelligentUI repository, so `../genui` is out of reach. Copy `bindings/typescript` into the repository, change the `file:` path in `apps/app/package.json`, and copy that folder before `pnpm install` in `docker/Dockerfile.app`.
- Their `pnpm test` and `pnpm build` build `@repo/design-system` first. Running `vitest` or `next build` directly in a fresh clone fails until it is built.

**The router** (`apps/agent/src/visualization_router.py`) picks one renderer per turn and tells the model to use it. The patch adds a `form` choice. When the classifier picks it, `renderGenui` is the only drawing tool offered; for every other choice `renderGenui` is removed from the turn. Charts and maps stay with their sandboxed renderer, and tables with A2UI. genui neither converts A2UI nor reads their HTML replies.

**The call** to `useGenuiTool()` is in `apps/app/src/app/page.tsx`, not inside `useGenerativeUIExamples`: that hook's tests pin the list of tools it registers.

## 5. Safety

- **Queries run without a click**, as soon as the program is complete. List only tools that read in `host.queries`. Everything that writes goes in `host.mutations`, which runs for a click. A tool in neither list is never called, and the program gets `tool-not-found`.
- **Links open only over `https:`**, checked before `host.openLink`. Keep the host's own check if it has an origin list.
- **Props are model output.** Draw them as React text. Do not pass them to `dangerouslySetInnerHTML`, `href` or `src`.
- **A click sends a visible user message**: the button's text, its context and the form's values. The user sees what is sent, and so does the model provider: do not ask for passwords or card numbers in a form.

## 6. Behaviour and limits

- **Controls are inactive while the program streams.** Draw them disabled until `snapshot.interactive`.
- **Parsing runs on the main thread.** Frames wait at least 16 ms and four times the last render's duration, so a slow program leaves the page usable, but one render cannot be interrupted. The evaluation budget counts steps, not time ([WebAssembly](https://whit3rabbit.github.io/genui/wasm.html)).
- **A trap kills the shared module instance.** Every reply on the page then reports an error until a reload. The recipe does not reload the module.
- **A program with errors stays on screen.** The model is told to call the tool again, which draws a second reply below the first.
- **`@ToAssistant`'s message and context are fixed at the click.** A `@Set` earlier in the same action changes `$variables` in the event, not a context already built from them.
- **An untouched field is absent from the values**, not an empty string.
- **OpenIntelligentUI's `sendPrompt` refuses text over 4,000 characters.** The error is shown and nothing is truncated.
- **`refresh` on a query has no timer here.** Call `reply.invalidate(statement)` on your own interval, and clear it when the reply leaves the screen.
- **State lives in the component.** A page reload redraws each program from its text with default values.
