// Run from the repository root after bindings/typescript/build-wasm.sh.
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { docsURL, layers, layout, pages } from "./layout.mjs";
import { catalog } from "./catalog.mjs";

const read = path => readFileSync(path, "utf8");
const out = "target/pages";
const write = (path, text) => writeFileSync(`${out}/${path}`, text);
const version = read("Cargo.toml").match(/^version = "(.*)"/m)[1];
const binding = "bindings/typescript";
const spec = JSON.parse(read("docs/libraries/intelligent-ui.json"));
const index = [];

rmSync(out, { force: true, recursive: true });
mkdirSync(out, { recursive: true });
for (const path of ["site/assets", "docs/schema", "docs/libraries", "docs/patches"]) {
  cpSync(path, out + path.slice(path.indexOf("/")), { recursive: true });
}

// Reuse the binding shipped in the repository. Its only import is the types module.
cpSync(`${binding}/genui_ffi.wasm`, `${out}/assets/genui_ffi.wasm`);
for (const mod of ["index", "types"]) {
  const js = stripTypeScriptTypes(read(`${binding}/src/${mod}.ts`));
  write(`assets/${mod}.js`, js.replaceAll('"./types.ts"', '"./types.js"'));
}

const programs = { ...catalog };
const reference = spec.componentGroups.map(group => {
  const entries = group.components.map(name => {
    const { signature, description } = spec.components[name];
    const summary = description.replace("[links](https://…)", "links");
    return `### ${name}\n\n${summary}\n\n<!-- demo:${name} -->\n\n\`\`\`ts\n${signature}\n\`\`\``;
  });
  // Keep the Text component's own anchor distinct from the section.
  return `## ${group.name === "Text" ? "Typography" : group.name}\n\n${entries.join("\n\n")}`;
}).join("\n\n");

function markdown(page) {
  const { id, group, title } = page;
  const custom = ["index", "components", "library", "quickstart"].includes(id);
  const source = custom ? `site/${id}.md` : id === "c" ? "site/recipes/c.md" : `docs/${id.toUpperCase()}.md`;
  let body = read(source).replace(/^# .*\n+/, "").replace("<!-- catalog -->", reference);
  // The sidebar replaces the two hand-written tables of contents on the web.
  body = body.replace(/^## Contents\n[\s\S]*?(?=^## )/m, "");
  if (group === "Languages") {
    if (id !== "c") {
      body = read(`site/recipes/${id}.md`) + "\n" + body.slice(body.indexOf("## 1."));
    }
    if (id !== "rust") {
      body = body.replace("## Add to your project", `## Add to your project

These paths assume a Rust toolchain and a checkout next to your app. From your project directory, clone once if needed.

\`\`\`bash
git clone https://github.com/whit3rabbit/genui.git ../genui
\`\`\``);
    }
    if (id !== "c") {
      body = body.replace("## First render", `## First render

Save the [quickstart library](${docsURL}library.json) as \`library.json\` in your working directory. This example prints the [expected text node](${docsURL}quickstart.html#draw-the-result).`);
    }
  }
  const plain = body.replace(/<!-- demo:(\w+) -->/g, (_, name) => {
    const program = programs[name] ??= read(`site/examples/${name}.oui`).trim();
    return `\`\`\`openui\n${program}\n\`\`\``;
  })
    .replace("<!-- picker -->", `[Browse the interactive component library](${docsURL}library.html)`)
    .replace("<!-- languages -->", pages.filter(p => p.group === "Languages")
      .map(p => `- [${p.title}](${docsURL}${p.id}.html)`).join("\n"))
    .replace(/\]\((\.\.\/[^)]+)\)/g, (_, href) => `](${link(href)})`);
  write(`${id}.md`, `# ${title}\n\n${plain}`);
  return { source, body };
}

function link(href) {
  if (href.startsWith("../")) {
    const kind = (href.startsWith("../bindings/") || href.endsWith("/")) ? "tree" : "blob";
    return `https://github.com/whit3rabbit/genui/${kind}/main/${href.slice(3)}`;
  }
  // Published Markdown travels with the reader. HTML links also need to work on localhost.
  if (href.startsWith(docsURL)) {
    const path = href.slice(docsURL.length);
    return !path || path.startsWith("#") ? "index.html" + path : path;
  }
  return href;
}

function html(body) {
  // GFM keeps the existing numbered heading anchors and handles nested code fences.
  return execFileSync("pandoc", ["-f", "gfm", "-t", "html5", "--wrap=none"], {
    input: body, encoding: "utf8",
  }).replace(/href="([^"]+)"/g, (_, href) => `href="${link(href)}"`)
    .replace(/<a [^>]*aria-hidden="true"[^>]*><\/a>/g, "")
    .replace(/<table[\s>][\s\S]*?<\/table>/g, table => `<div class="table-wrap">${table}</div>`);
}

function text(html) {
  return html.replace(/<[^>]+>/g, "").replaceAll("&quot;", '"').replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">").replaceAll("&amp;", "&").replace(/\s+/g, " ").trim();
}

for (const page of pages) {
  const { source, body } = markdown(page);
  const article = html(body.replace(/```mermaid\n[\s\S]*?```/, "<!-- layers -->"))
    .replace("<!-- layers -->", layers);
  const sections = [{ level: 1, hash: "overview", label: page.title, start: 0 }];
  for (const match of article.matchAll(/<h([23]) id="([^"]+)">(.+?)<\/h\d>/g)) {
    sections.push({ level: +match[1], hash: match[2], label: match[3], start: match.index });
  }
  sections.forEach(({ hash, label, start }, i) => {
    index.push({ page: page.title, label: text(label), url: `${page.id}.html#${hash}`,
      body: text(article.slice(start, sections[i + 1]?.start)) });
  });
  write(`${page.id}.html`, layout(page, version, source, article, sections));
}
write("search.json", JSON.stringify(index));
write("assets/examples.json", JSON.stringify(programs));
write("library.json", read("site/quickstart.md").match(/\x60{3}json\n([\s\S]*?)\x60{3}/)[1]);
console.log(`Built ${pages.length} pages and indexed ${index.length} sections in ${out}`);
