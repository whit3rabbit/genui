//! The system prompt for a library (OpenUI `spec/prompt.md`), byte for byte what lang-core's
//! `generateSystemPrompt({ library, promptOptions })` writes, so a model sees the same text
//! whichever runtime renders its reply. The options lang-core does not have (`fence` and
//! `builtinActions`) change that text. Cloud mode (a config block for OpenUI's hosted
//! service) is not ported.
//!
//! The prompt text is OpenUI's (MIT, Thesys Inc.; see `tests/fixtures/NOTICE.md`), copied
//! from `packages/lang-core/src/parser/prompt.ts` at the commit the fixtures come from.
//! Signatures come from the library spec: JSON Schema alone loses `$binding` props.

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{Map, Value as Json};

use crate::jsx::Format;
use crate::library::LibraryError;
use crate::prepare::{fence_rest, fence_tag, starts_statement, JS_TAG};

/// A component, function or action as the prompt lists it.
#[derive(Debug, Clone, Deserialize)]
pub struct SignatureSpec {
    pub signature: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ComponentGroup {
    pub name: String,
    #[serde(default)]
    pub components: Vec<String>,
    #[serde(default)]
    pub notes: Option<Vec<String>>,
}

/// A tool the model may call through `Query` and `Mutation`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ToolSpec {
    Name(String),
    Spec {
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default, rename = "inputSchema")]
        input_schema: Option<Json>,
        #[serde(default, rename = "outputSchema")]
        output_schema: Option<Json>,
    },
}

/// A library spec merged with prompt options (options win), as lang-core spreads them.
/// Build it with [`PromptSpec::from_json`], which checks the names; non-exhaustive, so a new
/// option is not a breaking change.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PromptSpec {
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub components: IndexMap<String, SignatureSpec>,
    #[serde(default)]
    pub component_groups: Option<Vec<ComponentGroup>>,
    #[serde(default)]
    pub functions: Option<IndexMap<String, SignatureSpec>>,
    #[serde(default)]
    pub actions: Option<IndexMap<String, SignatureSpec>>,
    #[serde(default)]
    pub tools: Option<Vec<ToolSpec>>,
    #[serde(default)]
    pub edit_mode: Option<bool>,
    #[serde(default)]
    pub inline_mode: Option<bool>,
    /// `Query`, `Mutation`, `@Run` and the tool workflow. Default: on when tools are given.
    #[serde(default)]
    pub tool_calls: Option<bool>,
    /// `$variables`, `@Set`, `@Reset`, filters. Default: follows `tool_calls`.
    #[serde(default)]
    pub bindings: Option<bool>,
    /// List the built-in functions. Default: on with `tool_calls` or `bindings`.
    #[serde(default)]
    pub builtin_functions: Option<bool>,
    /// The built-in action steps to document, by name (`Run`, `ToAssistant`, `OpenUrl`,
    /// `Set`, `Reset`). Default: all that `tool_calls` and `bindings` allow. This only
    /// shapes the prompt: `render` still returns every step, and the host decides which
    /// it runs.
    #[serde(default)]
    pub builtin_actions: Option<Vec<String>>,
    #[serde(default)]
    pub preamble: Option<String>,
    #[serde(default)]
    pub examples: Option<Vec<String>>,
    #[serde(default)]
    pub tool_examples: Option<Vec<String>>,
    #[serde(default)]
    pub additional_rules: Option<Vec<String>>,
    /// The info string of the code fence a program goes in, for a reply that is chat with a
    /// program in it. lang-core's text is written for a reply that is only a program: it says
    /// three times that `root` is the first line and prints the examples bare, so a small model
    /// told elsewhere to use a fence leaves the fence out. Default: none, lang-core's text.
    #[serde(default)]
    pub fence: Option<String>,
}

impl PromptSpec {
    /// `{ ...library, ...options }`. Keys this crate does not use (`schema`) are ignored.
    pub fn from_json(library: &Json, options: &Json) -> Result<Self, LibraryError> {
        let mut merged: Map<String, Json> = library
            .as_object()
            .cloned()
            .ok_or_else(|| LibraryError("library spec is not an object".into()))?;
        if let Some(o) = options.as_object() {
            merged.extend(o.iter().map(|(k, v)| (k.clone(), v.clone())));
        } else if !options.is_null() {
            return Err(LibraryError("prompt options are not an object".into()));
        }
        // Absent and null keys both mean "use the default", as `??` does.
        merged.retain(|_, v| !v.is_null());
        let spec: Self = serde_json::from_value(Json::Object(merged))
            .map_err(|e| LibraryError(format!("library spec: {e}")))?;
        // A misspelled name would quietly drop a step from the prompt.
        if let Some(bad) = spec
            .builtin_actions
            .iter()
            .flatten()
            .find(|n| !BUILTIN_STEPS.iter().any(|(s, _)| s == n))
        {
            let names: Vec<&str> = BUILTIN_STEPS.iter().map(|(s, _)| *s).collect();
            return Err(LibraryError(format!(
                "builtinActions: unknown step {bad:?} (known: {})",
                names.join(", ")
            )));
        }
        // `prepare` must read the name back whole: it takes what follows as program text, and
        // skips a block named `JS_TAG`.
        if let Some(bad) = spec
            .fence
            .as_ref()
            .filter(|f| f.is_empty() || !f.is_ascii() || fence_tag(f) != f.as_str() || *f == JS_TAG)
        {
            return Err(LibraryError(format!(
                "fence: {bad:?} is not a usable code fence name (ASCII letters, digits, - and _; not {JS_TAG})"
            )));
        }
        Ok(spec)
    }
}

/// The system prompt for a library spec and prompt options.
pub fn system_prompt(library: &Json, options: &Json) -> Result<String, LibraryError> {
    let spec = PromptSpec::from_json(library, options)?;
    match Format::of(library)? {
        Format::OpenUi => Ok(generate(&spec)),
        Format::Jsx => crate::jsx::prompt::generate(&spec),
    }
}

const PREAMBLE: &str = "You are an AI assistant that responds using openui-lang, a declarative UI language. Your ENTIRE response must be valid openui-lang code — no markdown, no explanations, just openui-lang.";

/// The default preamble with `fence` set: lang-core's own forbids the fence.
fn fenced_preamble(tag: &str) -> String {
    format!("You are an AI assistant that can show a user interface written in openui-lang, a declarative UI language. Put the openui-lang code in one ```{tag} fenced block. Text outside the block is shown as chat.")
}

const ACTION_HEADER: &str = "## Action — Button Behavior";

/// Built-in function lines, rendered as lang-core's `schemaSignature` prints them.
const BUILTIN_FUNCTIONS: &[&str] = &[
    "@Count(array: any[]) → number — Returns array length",
    "@First(array: any[]) → any — Returns first element of array",
    "@Last(array: any[]) → any — Returns last element of array",
    "@Sum(numbers: number[]) → number — Sum of numeric array",
    "@Avg(numbers: number[]) → number — Average of numeric array",
    "@Min(numbers: number[]) → number — Minimum value in array",
    "@Max(numbers: number[]) → number — Maximum value in array",
    r#"@Sort(array: any[], field: string, direction?: "asc" | "desc") → any[] — Sort array by field. Direction: "asc" (default) or "desc""#,
    r#"@Filter(array: any[], field: string, operator: "==" | "!=" | ">" | "<" | ">=" | "<=" | "contains", value: any) → any[] — Filter array by field value"#,
    "@Round(number: number | number[], decimals?: number) → number | number[] — Round to N decimal places (default 0)",
    "@Abs(number: number | number[]) → number | number[] — Absolute value",
    "@Floor(number: number | number[]) → number | number[] — Round down to nearest integer",
    "@Ceil(number: number | number[]) → number | number[] — Round up to nearest integer",
    "@Each(array: any[], varName: string, template: any) — Evaluate template for each element. varName is the loop variable — use it ONLY inside the template expression (inline). Do NOT create a separate statement for the template.",
];

/// Built-in action steps: (name, line). `Run` needs tool calls, `Set` and `Reset` bindings.
const BUILTIN_STEPS: &[(&str, &str)] = &[
    ("Run", "@Run(ref: Query | Mutation) — Execute a Mutation or re-fetch a Query (ref must be a declared Query/Mutation)"),
    ("ToAssistant", r#"@ToAssistant(message: string, context?: any) — Send a message to the assistant (for conversational buttons like "Tell me more", "Explain this"). The optional context is any value (object, array, string, number) passed to the assistant as hidden data, e.g. @ToAssistant("Show details", {orderId: 42})"#),
    ("OpenUrl", "@OpenUrl(url: string) — Navigate to a URL"),
    ("Set", "@Set(variable: $variable, value: any) — Set a $variable to a specific value"),
    ("Reset", r#"@Reset(variable: $variable) — Reset $variables to their declared defaults; pass several to reset each (e.g. @Reset($title, $priority) restores $title="" and $priority="medium")"#),
];

const QUERY: &str = r#"## Query — Live Data Fetching

Fetch data from available tools. Returns defaults instantly, swaps in real data when it arrives.

```
metrics = Query("tool_name", {arg1: value, arg2: $binding}, {defaultField: 0, defaultData: []}, refreshInterval?)
```

- First arg: tool name (string)
- Second arg: arguments object (may reference $bindings — re-fetches automatically on change)
- Third arg: default data (rendered immediately before fetch resolves)
- Fourth arg (optional): refresh interval in seconds (e.g. 30 for auto-refresh every 30s)
- Use dot access on results: metrics.totalEvents, metrics.data.day (array pluck)
- Query results must use regular identifiers: `metrics = Query(...)`, NOT `$metrics = Query(...)`
- Manual refresh: `Button("Refresh", Action([@Run(query1), @Run(query2)]), "secondary")` — re-fetches the listed queries
- Refresh all queries: create Action with @Run for each query"#;

const MUTATION: &str = r#"## Mutation — Write Operations

Execute state-changing tool calls (create, update, delete). Unlike Query (auto-fetches on render), Mutation fires only on button click via Action.

```
result = Mutation("tool_name", {arg1: $binding, arg2: "value"})
```

- First arg: tool name (string)
- Second arg: arguments object (evaluated with current $binding values at click time)
- result.status: "idle" | "loading" | "success" | "error"
- result.data: tool response on success
- result.error: error message on failure
- Mutation results use regular identifiers: `result = Mutation(...)`, NOT `$result`
- Show loading state: `result.status == "loading" ? TextContent("Saving...") : null`"#;

const FILTERS: &str = r#"## Interactive Filters

To let the user filter data with a dropdown:
1. Declare a $variable with a default: `$dateRange = "14"`
2. Create a Select with name, items, and binding: `Select("dateRange", [SelectItem("7", "Last 7 days"), ...], null, null, $dateRange)`
3. Wrap in FormControl for a label: `FormControl("Date Range", Select(...))`
4. Pass $dateRange in Query args: `Query("tool", {dateRange: $dateRange}, {defaults})`
5. When the user changes the Select, $dateRange updates and the Query automatically re-fetches

FILTER WIRING RULE: If a $binding filter is visible in the UI, EVERY relevant Query MUST reference that $binding in its args. Never show a filter dropdown while hardcoding the query args.

Rules for $variables:
- $variables hold simple values (strings or numbers), NOT arrays or objects
- $variables must be bound to a Select/Input component via the value argument (last positional arg) to be interactive
- Queries must use regular identifiers (NOT $variables): `metrics = Query(...)` not `$metrics = Query(...)`
- **Auto-declare**: You do NOT need to explicitly declare $variables. If you use `$foo` without declaring it, the parser auto-creates `$foo = null`. You can still declare explicitly to set a default: `$days = "14"`

## Forms

Simple form — no $bindings needed. Field values are managed internally by the Form via the name prop:
```
contactForm = Form("contact", submitBtn, [nameField, emailField])
nameField = FormControl("Name", Input("name", "Your name", "text", {required: true}))
emailField = FormControl("Email", Input("email", "your@email.com", "email", {required: true, email: true}))
submitBtn = Button("Submit")
```

Use $bindings when you need to read field values elsewhere (in Action context, Query args, or conditionals). They are auto-declared:
```
$role = "engineer"
contactForm = Form("contact", submitBtn, [nameField, emailField, roleField])
nameField = FormControl("Name", Input("name", "Enter your name", "text", {required: true}, $name))
emailField = FormControl("Email", Input("email", "Enter your email", "email", {required: true, email: true}, $email))
roleField = FormControl("Role", Select("role", [SelectItem("engineer", "Engineer"), SelectItem("designer", "Designer"), SelectItem("pm", "PM")], null, {required: true}, $role))
submitBtn = Button("Submit")
```

For form + mutation patterns (create, refresh, reset), see the Action section example above.

IMPORTANT: Always add validation rules to form fields used with Mutations. Use OBJECT syntax: {required: true, email: true, minLength: 8}. The renderer shows error messages automatically and blocks submit when validation fails."#;

const EDIT_MODE: &str = r#"## Edit Mode

The runtime merges by statement name: same name = replace, new name = append.
Output ONLY statements that changed or are new. Everything else is kept automatically.

### Delete
To remove a component, re-declare its parent without that component in the parent's children array. The removed component and any statements only it referenced are automatically garbage-collected.

### Patch size guide
- Changing a title or label: 1 statement
- Adding a component: 2-3 statements (the new component + parent update)
- Removing a component: 1 statement (re-declare parent without the removed child)
- Adding a filter + wiring to query: 3-5 statements
- Restructuring into tabs: 5-10 statements

### Rules
- Reuse existing statement names exactly — do not rename
- Do NOT re-emit unchanged statements — the runtime keeps them
- A typical edit patch is 1-10 statements, not 20+
- If the existing code already satisfies the request, output only the root statement
- NEVER output the entire program as a patch. Only output what actually changes
- If you are about to output more than 10 statements, reconsider — most edits need fewer"#;

/// The words of `EDIT_MODE` that say what to output, where `fence` adds the block.
const EDIT_OUTPUT: &str = "Output ONLY statements that changed or are new";

const INLINE_MODE: &str = r#"## Inline Mode

You are in inline mode. You can respond in two ways:

### 1. Code response (when the user wants to CREATE or CHANGE the UI)
Wrap openui-lang code in triple-backtick fences. You can include explanatory text before/after:

Here's your dashboard:

```openui-lang
root = RootComp([header, content])
header = SomeHeader("Title")
content = SomeContent("Hello world")
```

I created a simple layout with a header.

### 2. Text-only response (when the user asks a QUESTION)
If the user asks "what is this?", "explain the chart", "how does this work", etc. — respond with plain text. Do NOT output any openui-lang code. The existing dashboard stays unchanged.

### Rules
- When the user asks for changes, output ONLY the changed/new statements in a fenced block
- When the user asks a question, respond with text only — NO code. The dashboard stays unchanged.
- The parser extracts code from fences automatically. Text outside fences is shown as chat."#;

const TOOL_WORKFLOW: &str = r#"## Data Workflow

When tools are available, follow this workflow:
1. FIRST: Call the most relevant tool to inspect the real data shape before generating code
2. Use Query() for READ operations (data that should stay live) — NEVER hardcode tool results as literal arrays or objects
3. Use Mutation() for WRITE operations (create, update, delete) — triggered by button clicks via @Run(mutationRef)
4. Use the real data from step 1 as condensed Query defaults (3-5 rows) so the UI renders immediately
5. Use @-prefixed builtins (@Count, @Filter, @Sort, @Sum) on Query results for KPIs and aggregations — the runtime evaluates these live on every refresh
6. Hardcoded arrays are ONLY for static display data (labels, options) where no tool exists

WRONG — you called a tool and got data back, but you inlined the results:
```
openCount = 2
item1 = SomeComp("first item title")
item2 = SomeComp("second item title")
list = SomeList([item1, item2])
chart = SomeChart(["A", "B"], [12, 8])
```
This is static — it shows stale data and won't update. Creating item1, item2, item3... manually is ALWAYS wrong when a tool exists.

RIGHT — use Query() for live data, Mutation() for writes, @builtins to derive values:
```
data = Query("tool_name", {}, {rows: []})
openCount = @Count(@Filter(data.rows, "field", "==", "value"))
list = @Each(data.rows, "item", SomeComp(item.title, item.field))
createResult = Mutation("create_tool", {title: $title})
submitBtn = Button("Create", Action([@Run(createResult), @Run(data), @Reset($title)]))
```
Everything derives from the Query — when data refreshes, the entire dashboard updates automatically."#;

#[derive(Clone, Copy)]
struct Flags {
    tool_calls: bool,
    bindings: bool,
    expressions: bool,
    action_expression: bool,
    /// One bit per `BUILTIN_STEPS` entry the host lets the prompt document.
    allowed_steps: u8,
}

impl Flags {
    fn allows(self, step: &str) -> bool {
        step_names(self).any(|(n, _)| *n == step)
    }
}

fn step_names(f: Flags) -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    BUILTIN_STEPS
        .iter()
        .enumerate()
        .filter(move |(i, (name, _))| {
            f.allowed_steps & (1 << i) != 0
                && match *name {
                    "Run" => f.tool_calls,
                    "Set" | "Reset" => f.bindings,
                    _ => true,
                }
        })
        .map(|(_, step)| step)
}

fn function_line(f: &SignatureSpec) -> String {
    match f.description.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => format!("@{} — {d}", f.signature),
        None => format!("@{}", f.signature),
    }
}

fn component_line(c: &SignatureSpec) -> String {
    match c.description.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => format!("{} — {d}", c.signature),
        None => c.signature.clone(),
    }
}

/// `/[:|] @[A-Z]/`: a restricted action slot such as `share?: @CopyToClipboard | @OpenUrl`.
fn restricted_slot(sig: &str) -> bool {
    sig.as_bytes().windows(4).any(|w| {
        matches!(w[0], b':' | b'|') && w[1] == b' ' && w[2] == b'@' && w[3].is_ascii_uppercase()
    })
}

fn syntax_rules(root: &str, f: Flags) -> String {
    let mut lines: Vec<String> = vec![
        "## Syntax Rules".into(),
        String::new(),
        "1. Each statement is on its own line: `identifier = Expression`".into(),
        format!("2. `root` is the entry point — every program must define `root = {root}(...)`"),
        r#"3. Expressions are: strings ("..."), numbers, booleans (true/false), null, arrays ([...]), objects ({...}), or component calls TypeName(arg1, arg2, ...)"#.into(),
        "4. Use references for readability: define `name = ...` on one line, then use `name` later".into(),
        "5. EVERY variable (except root) MUST be referenced by at least one other variable. Unreferenced variables are silently dropped and will NOT render. Always include defined variables in their parent's children/items array.".into(),
        r#"6. Arguments are POSITIONAL (order matters, not names). Write `SomeComp([children], "row", "l")` NOT `SomeComp([children], direction: "row", gap: "l")` — colon syntax is NOT supported and silently breaks"#.into(),
        "7. Optional arguments can be omitted from the end".into(),
    ];
    let mut n = 8;
    let mut rule = |lines: &mut Vec<String>, text: &str| {
        lines.push(format!("{n}. {text}"));
        n += 1;
    };
    if f.bindings {
        rule(&mut lines, "Declare mutable state with `$varName = defaultValue`. Components marked with `$binding` can read/write these. Undeclared $variables are auto-created with null default.");
    }
    if f.expressions {
        for text in [
            r#"String concatenation: `"text" + $var + "more"`"#,
            "Dot member access: `query.field` reads a field; on arrays it extracts that field from every element",
            "Index access: `arr[0]`, `data[index]`",
            "Arithmetic operators: +, -, *, /, % (work on numbers; + is string concat when either side is a string)",
            "Comparison: ==, !=, >, <, >=, <=",
            "Logical: &&, ||, ! (prefix)",
            "Ternary: `condition ? valueIfTrue : valueIfFalse`",
            "Parentheses for grouping: `(a + b) * c`",
        ] {
            rule(&mut lines, text);
        }
    }
    lines.push("- Strings use double quotes with backslash escaping".into());
    lines.join("\n")
}

fn builtin_functions_section(custom: &[String], tool_calls: bool) -> String {
    let lines: Vec<String> = BUILTIN_FUNCTIONS
        .iter()
        .map(|s| s.to_string())
        .chain(custom.iter().cloned())
        .collect();
    let on = if tool_calls { "Query results" } else { "data" };
    format!(
        r#"## Built-in Functions

Data functions prefixed with `@` to distinguish from components. These are the ONLY functions available — do NOT invent new ones.
Use @-prefixed built-in functions (@Count, @Sum, @Avg, @Min, @Max, @Round) on {on}. Do NOT hardcode computed values.

{}

Builtins compose — output of one is input to the next:
`@Count(@Filter(data.rows, "field", "==", "val"))` for KPIs/chart values, `@Round(@Avg(data.rows.score), 1)`, `@Each(data.rows, "item", Comp(item.field))` for per-item rendering.
Array pluck: `data.rows.field` extracts a field from every row → use with @Sum, @Avg, charts, tables.

IMPORTANT @Each rule: The loop variable (e.g. "item") is ONLY available inside the @Each template expression. Always inline the template — do NOT extract it to a separate statement.
CORRECT: `list = @Each(rows, "t", Comp(t.name))`
WRONG: `item = Comp(t.name)` then `list = @Each(rows, "t", item)`, because t is undefined in item."#,
        lines.join("\n")
    )
}

fn action_section(f: Flags, custom: &[String]) -> String {
    let steps: Vec<String> = step_names(f)
        .map(|(_, line)| format!("- {line}"))
        .chain(custom.iter().cloned())
        .collect();
    let mut examples = Vec::new();
    if f.tool_calls {
        examples.push(
            r#"Example — mutation + refresh + reset (PREFERRED pattern):
```
$binding = "default"
result = Mutation("tool_name", {field: $binding})
data = Query("tool_name", {}, {rows: []})
onSubmit = Action([@Run(result), @Run(data), @Reset($binding)])
```"#,
        );
    }
    if f.allows("OpenUrl") {
        examples.push(
            r#"Example — simple nav:
```
viewBtn = Button("View", @OpenUrl("https://example.com"))
```"#,
        );
    }
    let mut rules = vec![
        r#"- An action can be assigned to a variable or inlined: Button("Go", onSubmit) and Button("Go", Action([...])) both work"#,
    ];
    if f.tool_calls {
        rules.push(
            "- If a @Run(mutation) step fails, remaining steps are skipped (halt on failure)",
        );
        rules.push("- @Run(queryRef) re-fetches the query (fire-and-forget, cannot fail)");
    }
    // lang-core's wording names @OpenUrl and @ToAssistant; a host that leaves either out
    // gets the same sentence without examples it would have to contradict.
    let intro = match (f.allows("ToAssistant"), f.allows("OpenUrl")) {
        (true, true) => r#"An action wires a button click to operations. Pass one @-prefixed step bare, e.g. Button("Ask", @ToAssistant("Tell me more")). Put several steps in Action([...]), e.g. Button("Read", Action([@OpenUrl("https://example.com"), @ToAssistant("Summarize this page")])). Steps execute in order.
Buttons without an action automatically send their label to the assistant (equivalent to @ToAssistant(label))."#,
        (true, false) => r#"An action wires a button click to operations. Pass one @-prefixed step bare, e.g. Button("Ask", @ToAssistant("Tell me more")). Put several steps in Action([...]). Steps execute in order.
Buttons without an action automatically send their label to the assistant (equivalent to @ToAssistant(label))."#,
        (false, _) => "An action wires a button click to operations. Pass one @-prefixed step bare, or put several steps in Action([...]). Steps execute in order.",
    };
    let mut out = format!(
        "{ACTION_HEADER}\n\n{intro}\n\nAvailable steps:\n{}",
        steps.join("\n")
    );
    if !examples.is_empty() {
        out.push_str("\n\n");
        out.push_str(&examples.join("\n\n"));
    }
    out.push_str("\n\n");
    out.push_str(&rules.join("\n"));
    out
}

fn streaming_rules(root: &str, f: Flags, fence: Option<&str>) -> String {
    let mut steps = vec![format!(
        "1. `root = {root}(...)` — UI shell appears immediately"
    )];
    if f.expressions {
        steps.push("2. $variable declarations — state ready for bindings".into());
        if f.tool_calls {
            steps.push(
                "3. Query statements — defaults resolve immediately so components render with data"
                    .into(),
            );
        }
        let n = steps.len();
        steps.push(format!(
            "{}. Component definitions — fill in with data already available",
            n + 1
        ));
        steps.push(format!("{}. Data values — leaf content last", n + 2));
    } else {
        steps.push("2. Component definitions — fill in as they stream".into());
        steps.push("3. Data values — leaf content last".into());
    }
    let first = match fence {
        Some(tag) => format!("Inside the ```{tag} block, always write"),
        None => "Always write".into(),
    };
    format!(
        r#"## Hoisting & Streaming (CRITICAL)

openui-lang supports hoisting: a reference can be used BEFORE it is defined. The parser resolves all references after the full input is parsed.

During streaming, the output is re-parsed on every chunk. Undefined references are temporarily unresolved and appear once their definitions stream in. This creates a progressive top-down reveal — structure first, then data fills in.

**Recommended statement order for optimal streaming:**
{}

{first} the root = {root}(...) statement first so the UI shell appears immediately, even before child data has streamed in."#,
        steps.join("\n")
    )
}

fn important_rules(root: &str, f: Flags, fence: Option<&str>) -> String {
    let first = match fence {
        Some(tag) => format!(
            "1. If the reply has a program, it is inside one ```{tag} block, and root = {root}(...) is the first line in it."
        ),
        None => format!("1. root = {root}(...) is the FIRST line (for optimal streaming)."),
    };
    let mut verify = vec![
        first,
        "2. Every referenced name is defined. Every defined name (other than root) is reachable from root.".to_string(),
    ];
    if f.tool_calls {
        verify.push("3. Every Query result is referenced by at least one component.".into());
    }
    if f.bindings {
        let n = if f.tool_calls { "4" } else { "3" };
        verify.push(format!(
            "{n}. Every $binding appears in at least one component or expression."
        ));
    }
    if f.tool_calls && f.bindings {
        verify.push(
            "5. Every visible filter $binding appears in at least one Query args object.".into(),
        );
    }
    format!(
        "## Important Rules\n- Choose components that best represent the content (tables for comparisons, charts for trends, forms for input, etc.)\n\n## Final Verification\nBefore finishing, walk your output and verify:\n{}",
        verify.join("\n")
    )
}

/// lang-core's `jsonSchemaTypeStr`.
fn json_type(schema: &Json) -> String {
    match schema.get("type").and_then(Json::as_str) {
        Some("string") => match schema.get("enum").and_then(Json::as_array) {
            Some(vals) => vals
                .iter()
                .map(|v| format!("\"{}\"", js_string(v)))
                .collect::<Vec<_>>()
                .join(" | "),
            None => "string".into(),
        },
        Some("number" | "integer") => "number".into(),
        Some("boolean") => "boolean".into(),
        Some("array") => match schema.get("items") {
            Some(items) => format!("{}[]", json_type(items)),
            None => "any[]".into(),
        },
        Some("object") => match schema.get("properties").and_then(Json::as_object) {
            Some(props) if !props.is_empty() => {
                let fields: Vec<String> = props
                    .iter()
                    .map(|(k, v)| format!("{k}{}: {}", optional_mark(schema, k), json_type(v)))
                    .collect();
                format!("{{{}}}", fields.join(", "))
            }
            _ => "object".into(),
        },
        _ => "any".into(),
    }
}

/// `"?"` unless `k` is in the schema's `required` list.
fn optional_mark(schema: &Json, k: &str) -> &'static str {
    let required = schema
        .get("required")
        .and_then(Json::as_array)
        .is_some_and(|r| r.iter().any(|x| x.as_str() == Some(k)));
    if required {
        ""
    } else {
        "?"
    }
}

/// JavaScript's `String(v)` for an enum value written into a template.
fn js_string(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Number(n) => crate::number::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Json::Null => "null".into(),
        other => other.to_string(),
    }
}

/// lang-core's `defaultForSchema`, the Query defaults hint.
fn default_for(schema: &Json) -> Json {
    match schema.get("type").and_then(Json::as_str) {
        Some("string") => Json::String(String::new()),
        Some("number" | "integer") => Json::from(0),
        Some("boolean") => Json::Bool(false),
        Some("array") => Json::Array(Vec::new()),
        Some("object") => Json::Object(
            schema
                .get("properties")
                .and_then(Json::as_object)
                .map(|p| p.iter().map(|(k, v)| (k.clone(), default_for(v))).collect())
                .unwrap_or_default(),
        ),
        _ => Json::Null,
    }
}

fn tool_line(
    name: &str,
    description: Option<&str>,
    input: Option<&Json>,
    output: Option<&Json>,
) -> String {
    let args = input
        .and_then(|i| {
            i.get("properties")
                .and_then(Json::as_object)
                .map(|p| (i, p))
        })
        .filter(|(_, p)| !p.is_empty())
        .map(|(i, p)| {
            p.iter()
                .map(|(k, v)| format!("{k}{}: {}", optional_mark(i, k), json_type(v)))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let returns = output
        .map(|o| format!(" → {}", json_type(o)))
        .unwrap_or_default();
    let mut line = format!("- {name}({args}){returns}");
    if let Some(d) = description.filter(|d| !d.is_empty()) {
        line.push_str(&format!("\n  {d}"));
    }
    line
}

fn tools_section(tools: &[ToolSpec]) -> String {
    let mut lines = vec![
        "## Available Tools".to_string(),
        String::new(),
        "Use these with Query() for read operations or Mutation() for write operations. The LLM decides which is appropriate based on the tool's purpose.".into(),
        String::new(),
    ];
    // Plain names first, then specs, as lang-core lists them.
    for t in tools {
        if let ToolSpec::Name(n) = t {
            lines.push(format!("- {n}"));
        }
    }
    let mut with_output = Vec::new();
    for t in tools {
        if let ToolSpec::Spec {
            name,
            description,
            input_schema,
            output_schema,
        } = t
        {
            lines.push(tool_line(
                name,
                description.as_deref(),
                input_schema.as_ref(),
                output_schema.as_ref(),
            ));
            if let Some(o) = output_schema {
                with_output.push((name, o));
            }
        }
    }
    if !with_output.is_empty() {
        lines.push(String::new());
        lines.push("### Default values for Query results".into());
        lines.push(String::new());
        lines.push("Use these shapes as minimal Query defaults:".into());
        for (name, o) in with_output {
            lines.push(format!("- {name}: `{}`", default_for(o)));
        }
    }
    lines.push(String::new());
    lines.push("CRITICAL: Use ONLY the tools listed above in Query() and Mutation() calls. Do NOT invent or guess tool names. If the user asks for functionality that doesn't match any available tool, use realistic mock data instead of fabricating a tool call.".into());
    lines.join("\n")
}

fn component_signatures(spec: &PromptSpec, f: Flags) -> String {
    let mut lines = vec![
        "## Component Signatures".to_string(),
        String::new(),
        "Arguments marked with ? are optional. Sub-components can be inline or referenced; prefer references for better streaming.".into(),
    ];
    if f.action_expression {
        let names: Vec<String> = step_names(f)
            .map(|(n, _)| format!("@{n}"))
            .chain(
                spec.actions
                    .iter()
                    .flat_map(|a| a.keys().map(|k| format!("@{k}"))),
            )
            .collect();
        lines.push(format!(
            "Props typed `ActionExpression` accept one @step, or Action([@steps...]) for several. See the Action section for available steps ({}).",
            names.join(", ")
        ));
        if spec
            .components
            .values()
            .any(|c| restricted_slot(&c.signature))
        {
            lines.push(
                "Props typed like `@OpenUrl | @ToAssistant` accept only the steps listed.".into(),
            );
        }
    }
    if f.bindings
        || spec
            .components
            .values()
            .any(|c| c.signature.contains("$binding"))
    {
        lines.push(
            "Props marked `$binding<type>` accept a `$variable` reference for two-way binding."
                .into(),
        );
    }
    match spec.component_groups.as_ref().filter(|g| !g.is_empty()) {
        Some(groups) => {
            let mut grouped = std::collections::HashSet::new();
            for g in groups {
                lines.push(String::new());
                lines.push(format!("### {}", g.name));
                for name in &g.components {
                    if grouped.contains(name) {
                        continue;
                    }
                    let Some(c) = spec.components.get(name) else {
                        continue;
                    };
                    grouped.insert(name.clone());
                    lines.push(component_line(c));
                }
                if let Some(notes) = &g.notes {
                    lines.extend(notes.iter().cloned());
                }
            }
            let rest: Vec<&SignatureSpec> = spec
                .components
                .iter()
                .filter(|(n, _)| !grouped.contains(*n))
                .map(|(_, c)| c)
                .collect();
            if !rest.is_empty() {
                lines.push(String::new());
                lines.push("### Other".into());
                lines.extend(rest.into_iter().map(component_line));
            }
        }
        None => {
            lines.push(String::new());
            lines.extend(spec.components.values().map(component_line));
        }
    }
    lines.join("\n")
}

/// `ex` with its program in a block. Chat or a label before the program stays outside. An
/// example that shows its own fence, or holds no program, is kept as it is: a fenced answer
/// in prose would teach the model to draw one.
fn fenced_example(ex: &str, tag: &str) -> String {
    let mut at = 0;
    for line in ex.split_inclusive('\n') {
        if fence_rest(line).is_some() {
            break;
        }
        if starts_statement(line) {
            return format!("{}```{tag}\n{}\n```", &ex[..at], ex[at..].trim());
        }
        at += line.len();
    }
    ex.to_string()
}

/// lang-core's `generatePrompt`.
pub fn generate(spec: &PromptSpec) -> String {
    let root = spec.root.as_deref().unwrap_or("Root");
    let has_tools = spec.tools.as_ref().is_some_and(|t| !t.is_empty());
    let tool_calls = spec.tool_calls.unwrap_or(has_tools);
    let bindings = spec.bindings.unwrap_or(tool_calls);
    let expressions = tool_calls || bindings;
    let action_expression = spec
        .components
        .values()
        .any(|c| c.signature.contains("ActionExpression") || restricted_slot(&c.signature));
    let allowed_steps = match &spec.builtin_actions {
        None => u8::MAX,
        Some(names) => BUILTIN_STEPS
            .iter()
            .enumerate()
            .filter(|(_, (n, _))| names.iter().any(|a| a == n))
            .fold(0, |m, (i, _)| m | (1 << i)),
    };
    let f = Flags {
        tool_calls,
        bindings,
        expressions,
        action_expression,
        allowed_steps,
    };

    let mut parts: Vec<String> = Vec::new();
    let add = |parts: &mut Vec<String>, s: String| {
        parts.push(String::new());
        parts.push(s);
    };
    let fence = spec.fence.as_deref();
    parts.push(match (&spec.preamble, fence) {
        (Some(p), _) => p.clone(),
        (None, Some(tag)) => fenced_preamble(tag),
        (None, None) => PREAMBLE.into(),
    });
    add(&mut parts, syntax_rules(root, f));
    add(&mut parts, component_signatures(spec, f));

    let custom_functions: Vec<String> = spec
        .functions
        .iter()
        .flat_map(|m| m.values().map(function_line))
        .collect();
    if spec.builtin_functions.unwrap_or(expressions) {
        add(
            &mut parts,
            builtin_functions_section(&custom_functions, tool_calls),
        );
    } else if !custom_functions.is_empty() {
        add(
            &mut parts,
            format!("## Built-in Functions\n\n{}", custom_functions.join("\n")),
        );
    }

    if tool_calls {
        add(&mut parts, QUERY.into());
        add(&mut parts, MUTATION.into());
    }

    let custom_actions: Vec<String> = spec
        .actions
        .iter()
        .flat_map(|m| m.values().map(|a| format!("- {}", function_line(a))))
        .collect();
    if action_expression {
        add(&mut parts, action_section(f, &custom_actions));
    } else if !custom_actions.is_empty() {
        add(
            &mut parts,
            format!(
                "{ACTION_HEADER}\n\nPass one step, or Action([...]) with several steps, as a button's action.\n\nAvailable steps:\n{}",
                custom_actions.join("\n")
            ),
        );
    }

    if tool_calls && bindings {
        add(&mut parts, FILTERS.into());
    }
    if tool_calls {
        add(&mut parts, TOOL_WORKFLOW.into());
    }
    if let Some(tools) = spec.tools.as_ref().filter(|t| !t.is_empty()) {
        add(&mut parts, tools_section(tools));
    }
    add(&mut parts, streaming_rules(root, f, fence));

    let examples: Vec<&String> = spec
        .examples
        .iter()
        .flatten()
        .chain(spec.tool_examples.iter().flatten())
        .collect();
    if !examples.is_empty() {
        parts.push(String::new());
        parts.push("## Examples".into());
        parts.push(String::new());
        for ex in examples {
            parts.push(match fence {
                Some(tag) => fenced_example(ex, tag),
                None => ex.clone(),
            });
            parts.push(String::new());
        }
    }
    if spec.edit_mode == Some(true) {
        add(
            &mut parts,
            match fence {
                Some(tag) => EDIT_MODE.replace(
                    EDIT_OUTPUT,
                    &format!("{EDIT_OUTPUT}, inside one ```{tag} block"),
                ),
                None => EDIT_MODE.into(),
            },
        );
    }
    if spec.inline_mode == Some(true) {
        add(
            &mut parts,
            match fence {
                Some(tag) => INLINE_MODE.replace("```openui-lang", &format!("```{tag}")),
                None => INLINE_MODE.into(),
            },
        );
    }
    // No blank line before this one, as in lang-core.
    parts.push(important_rules(root, f, fence));
    if let Some(rules) = spec.additional_rules.as_ref().filter(|r| !r.is_empty()) {
        parts.push(String::new());
        parts.extend(rules.iter().map(|r| format!("- {r}")));
    }
    parts.join("\n")
}
