import { icon } from "./icons.mjs";

const repo = "https://github.com/whit3rabbit/genui";
export const docsURL = "https://whit3rabbit.github.io/genui/";
const groups = {
  "Getting started": [
    ["index", "Introduction", "book"],
    ["quickstart", "Quickstart", "bolt", "Library spec", "OpenUI", "Text view"],
    ["integrating", "Integration guide", "plug", "Model reply", "Stream", "App views"],
  ],
  "Components": [
    ["components", "Examples", "grid"],
    ["library", "Component library", "box", "Signature", "Schema", "Props"],
  ],
  "Languages": [
    ["rust", "Rust", "rust", "Rust", "genui-lang", "Rendered"],
    ["typescript", "TypeScript", "typescript", "TypeScript", "WebAssembly", "JSON"],
    ["python", "Python", "python", "Python", "ctypes", "Dictionary"],
    ["swift", "Swift", "swift", "Swift", "CGenui", "JSONValue"],
    ["go", "Go", "go", "Go", "cgo", "RenderResult"],
    ["kotlin", "Kotlin", "kotlin", "Kotlin", "JNI", "JsonValue"],
    ["c", "C / C++", "c", "C / C++", "genui.h", "JSON"],
  ],
  "Reference": [
    ["api", "API reference", "braces", "Library spec", "Render", "JSON tree"],
    ["jsx", "JSX pages", "code", "JSX", "Statements", "JSON tree"],
    ["wasm", "WebAssembly", "box", "Host", "Wasm module", "JSON"],
    ["copilotkit", "CopilotKit", "chat", "Agent", "renderGenui", "React"],
    ["architecture", "Architecture", "flow", "Parse", "Validate", "Evaluate"],
    ["testing", "Testing", "terminal", "Fixtures", "Bindings", "Checks"],
  ],
};

export const pages = Object.entries(groups).flatMap(([group, items]) =>
  items.map(([id, title, glyph, ...flow]) => ({ group, id, title, glyph, flow })));

const link = ({ id, title, glyph }, current) =>
  `<a href="${id}.html"${id === current ? ' aria-current="page"' : ""}>${icon(glyph)}${title}</a>`;

export const languages = `<div class="languages">${pages.filter(p => p.group === "Languages")
  .map(p => link(p).replace("</a>", icon("right") + "</a>")).join("")}</div>`;

// The Markdown uses Mermaid on GitHub. Keep the paths readable without loading a diagram runtime.
const hosts = pages.filter(p => p.group === "Languages");
export const layers = `<figure class="layers-map">
  <div>${hosts.filter(p => p.id !== "rust").map(p => link(p)).join("")}</div>
  <a href="api.html#6-c-abi-reference">genui-ffi <small>C ABI</small></a>
  ${link(hosts.find(p => p.id === "rust"))}
  <a href="rust.html#2-the-api-in-one-table">genui-lang <small>Rust core</small></a>
</figure>`;

function header(page, version) {
  const tab = page.group === "Components" ? "components" : page.id === "api" ? "api" : "index";
  return `<header><div class="bar">
    <button class="mobile" aria-label="Open navigation" data-dialog="navigation">${icon("menu")}</button>
    <a class="brand" href="index.html"><img width="33" height="33" src="assets/mark.svg" alt="">genui</a>
    <a class="version" title="Source for v${version}" href="${repo}/tree/v${version}">v${version}</a>
    <nav aria-label="Main">${[["index","Documentation"],["components","Components"],["api","API reference"]]
      .map(([id, name]) => `<a href="${id}.html"${tab === id ? ' aria-current="true"' : ""}>${name}</a>`).join("")}</nav>
    <button class="search" data-dialog="search" aria-label="Search documentation">${icon("search")}<span>Search docs...</span><kbd>⌘ K</kbd></button>
    <a class="github-link" href="${repo}" aria-label="GitHub repository">${icon("github")}</a>
    <button id="theme" aria-label="Toggle color theme">${icon("sun")}${icon("moon")}</button>
  </div></header>`;
}

function demo(name, picker = false) {
  return `<div class="demo" data-example="${name}">
    ${picker ? '<label class="picker">Component<select aria-label="Component"></select></label>' : ""}
    <div class="tabs">
      <button data-panel="preview" aria-pressed="true">${icon("eye")}Preview</button>
      <button data-panel="source" aria-pressed="false">${icon("code")}OpenUI</button>
      <button data-panel="json" aria-pressed="false">${icon("braces")}JSON</button>
      <button class="reset-demo" aria-label="Reset example" title="Reset example">${icon("reset")}</button>
      <button class="expand-demo" aria-label="Expand example" title="Expand example">${icon("expand")}${icon("close")}</button>
    </div>
    <div class="preview">Loading example…</div>
    <div class="source" hidden><pre><code></code></pre></div>
    <div class="json" hidden><pre><code></code></pre></div>
  </div>`;
}

function direction(page, prev) {
  if (!page) return "";
  return `<a href="${page.id}.html">${icon(prev ? "left" : "right")}<span><small>${prev ? "Previous" : "Next"}</small>${page.title}</span></a>`;
}

export function layout(page, version, source, article, sections) {
  const { id, title, flow, glyph } = page;
  const index = pages.indexOf(page);
  const sidebar = Object.keys(groups).map(group => `<section><strong>${group}</strong>
    ${pages.filter(p => p.group === group).map(p => link(p, id)).join("")}</section>`).join("");
  const toc = sections.filter(s => s.level <= 2 || id === "api" || id === "library")
    .map(s => `<a href="#${s.hash}" class="h${s.level}">${s.label.replace(/^\d+\.?\d*\.? /, "")}</a>`).join("");
  const illustration = flow.length
    ? `<div class="flow">${flow.map((step, i) => `<span>${icon([glyph, "layers", "braces"][i])}${step}</span>`).join(icon("right"))}</div>`
    : `<img class="art" src="assets/pipeline.svg" alt="OpenUI code flows through genui to become a UI in your app" width="800" height="210">`;
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${title} · genui docs</title>
  <meta name="description" content="genui documentation for ${title}. Render model replies as interactive UI in your app with OpenUI Lang.">
  <link rel="icon" href="assets/mark.svg">
  <script>try { document.documentElement.dataset.theme = localStorage.getItem('genui-theme') || 'light' } catch {}</script>
  <link rel="stylesheet" href="assets/site.css">
  <link rel="stylesheet" href="assets/catalog.css">
  <script type="module" src="assets/site.js"></script>
</head>
<body>
<a class="skip" href="#overview">Skip to content</a>
${header(page, version)}
<div class="shell">
  <nav aria-label="Documentation" class="side">${sidebar}</nav>
  <div class="mobile shortcuts">
    <button data-dialog="navigation">${icon(glyph)}${title}</button>
    <button data-dialog="contents">${icon("list")}On this page</button>
  </div>
  <main id="overview">
    ${illustration}
    <div class="heading"><h1>${title}</h1>
      <button class="copy-page" data-markdown="${id}.md" title="Copy page as Markdown" aria-label="Copy page as Markdown">${icon("copy")}<span>Copy page</span></button>
    </div>
    <article class="${id}">${article.replace(/<!-- demo:(\w+) -->/g, (_, name) => demo(name))
      .replace("<!-- picker -->", demo("Card", true) + `<p class="downloads">Download
        <a href="assets/genui_ffi.wasm" download>genui_ffi.wasm</a> and
        <a href="libraries/intelligent-ui.json" download>intelligent-ui.json</a>
        (<a href="libraries/NOTICE.md">MIT notice</a>).</p>`)
      .replace("<!-- languages -->", languages)}</article>
    <nav aria-label="Adjacent pages" class="pager">${direction(pages[index-1], true)}${direction(pages[index+1], false)}</nav>
    <footer>genui <a href="${repo}/blob/main/LICENSE">MIT license</a> · <a href="libraries/NOTICE.md">OpenUI credits</a></footer>
  </main>
  <aside>
    <strong>${icon("list")}On this page</strong>
    <nav class="outline" aria-label="On this page">${toc}</nav>
    <div class="related">
      <a href="${repo}/edit/main/${source}">${icon("edit")}Edit this page</a>
      <a href="${repo}/issues/new">${icon("issue")}Report an issue</a>
    </div>
  </aside>
</div>
<dialog id="search" aria-label="Search docs">
  <form method="dialog">${icon("search")}<input type="search" placeholder="Search documentation" aria-label="Search documentation" autofocus autocomplete="off"><button aria-label="Close search">${icon("close")}</button></form>
  <div class="results"></div>
</dialog>
${["navigation","contents"].map(name => `<dialog id="${name}" class="drawer" aria-label="${name}">
  <form method="dialog"><button aria-label="Close menu">${icon("close")}</button></form>
</dialog>`).join("")}
<dialog id="expanded" aria-label="Expanded example"></dialog>
<div id="status" role="status"></div>
</body></html>`;
}
