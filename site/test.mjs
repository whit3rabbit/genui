import assert from "node:assert/strict";
import { existsSync, globSync, readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { loadGenui } from "../target/pages/assets/index.js";
import { docsURL, pages } from "./layout.mjs";

const folder = "target/pages/";
const read = file => readFileSync(folder + file, "utf8");
const genui = await loadGenui(readFileSync(folder + "assets/genui_ffi.wasm"));
const programs = JSON.parse(read("assets/examples.json"));

const html = new Map(pages.map(({ id }) => [id + ".html", read(id + ".html")]));

function check(href, file) {
  if (href.startsWith(docsURL)) href = href.slice(docsURL.length) || "index.html";
  else if (href.startsWith("https://")) return;
  const [target, hash] = href.split("#");
  const path = target || (html.has(file) ? file : "index.html");
  assert.ok(existsSync(folder + path), `${file} links to missing ${href}`);
  if (hash) assert.ok(html.get(path)?.includes(`id="${hash}"`), `${file}: ${href}`);
}

test("README previews exist", () => {
  const markdown = readFileSync("README.md", "utf8");
  for (const [, path] of markdown.matchAll(/(?:src|srcset)="([^"]+)"/g)) {
    assert.ok(existsSync(path), path);
  }
});

test("project guides and copied Markdown link to the published docs", () => {
  const files = globSync([
    "AGENTS.md", "README.md", "bindings/*/README.md", "crates/*/README.md",
    "docs/**/*.md", "site/**/*.md", "target/pages/*.md",
  ]);
  for (const file of files) {
    const markdown = readFileSync(file, "utf8");
    for (const [, href] of markdown.matchAll(/(?:\]\(|href=")([^)"\s]+)/g)) {
      if (href.startsWith(docsURL)) {
        check(href, file);
      } else {
        // Code, repository instructions, licenses and third-party references stay at their source.
        assert.doesNotMatch(href, /^https?:\/\/(?:github\.com\/whit3rabbit\/genui\/(?:blob|tree)\/[^/]+\/docs\/|whit3rabbit\.github\.io\/)/, file);
        if (!href.startsWith("https://") && !href.endsWith("AGENTS.md") && !href.endsWith("NOTICE.md")) {
          assert.doesNotMatch(href, /(?:^#|\.(?:md|html)(?:#|$)|(?:^|\/)docs\/)/, `${file}: ${href}`);
        }
      }
    }
  }
});

test("all site assets, internal links, section anchors and search results resolve", () => {
  for (const [file, content] of html) {
    for (const [, href] of content.matchAll(/(?:href|src|data-markdown)="([^"]+)"/g)) check(href, file);
    for (const [, name] of content.matchAll(/data-example="(\w+)"/g)) assert.ok(programs[name], name);
    assert.match(content, /<nav class="outline"[^>]*><a href="#overview"/);
  }
  for (const { url } of JSON.parse(read("search.json"))) check(url, "search.json");
});

test("quickstart library produces the documented root", () => {
  const library = genui.library(read("library.json"));
  try {
    const frame = library.render('root = Text("Hello, genui!")');
    assert.deepEqual(frame.root, { type: "Text", props: { text: "Hello, genui!" } });
    assert.deepEqual(frame.errors, []);
  } finally {
    library.free();
  }
});

const examples = {
  weather: ["72°F", "$unit", "°C", "22°C"],
  chart: ["48 km", "$view", "Walk", "36 km"],
  slider: ["$60 / month", "$seats", 8, "$96 / month"],
  checklist: ["1 of 3 packed", "$camera", true, "2 of 3 packed"],
  counter: ["2 guests", null, null, "3 guests"],
};

test("published examples use the built module and update after input", () => {
  const lib = genui.library(read("libraries/intelligent-ui.json"));
  const files = readdirSync("site/examples");
  assert.equal(files.length, Object.keys(examples).length);
  for (const [name, [initial, key, value, updated]] of Object.entries(examples)) {
    const stream = lib.stream();
    try {
      stream.push(programs[name]);
      const check = expected => {
        const frame = stream.finish();
        assert.deepEqual(frame.errors, []);
        assert.deepEqual(frame.diagnostics, []);
        assert.deepEqual(frame.unresolved, []);
        assert.ok(JSON.stringify(frame.root).includes(JSON.stringify(expected)), name + ": " + expected);
      };
      check(initial);
      if (key) stream.setState(key, value);
      else stream.dispatch("/props/children/0/props/children/2/props/children/1/props/action");
      check(updated);
    } finally {
      stream.free();
    }
  }
  lib.free();
});

test("every component has a live example evaluated by the packaged WASM library", () => {
  const spec = readFileSync("bindings/typescript/intelligent-ui.json", "utf8");
  assert.equal(spec, read("libraries/intelligent-ui.json"));
  const { components, componentGroups } = JSON.parse(spec);
  const names = Object.keys(components);
  const demos = [...read("library.html").matchAll(/data-example="(\w+)"/g)].map(m => m[1]);
  assert.deepEqual(demos, componentGroups.flatMap(group => group.components));
  assert.deepEqual(demos.sort(), names.sort());
  assert.match(read("wasm.html"), /class="picker"/);

  const library = genui.library(spec);
  try {
    for (const name of names) {
      const frame = library.render(programs[name]);
      assert.deepEqual(frame.errors, [], name);
      assert.deepEqual(frame.diagnostics, [], name);
      assert.deepEqual(frame.unresolved, [], name);
      assert.equal(frame.incomplete, false, name);
      assert.ok(JSON.stringify(frame.root).includes(`"type":"${name}"`), name);
    }
  } finally {
    library.free();
  }
});

test("clearing a date and changing components leaves no invalid or stale state", () => {
  const library = genui.library(read("libraries/intelligent-ui.json"));
  const stream = library.stream();
  try {
    stream.push(programs.DatePicker);
    stream.finish();
    stream.setState("$start", "");
    const cleared = stream.finish();
    assert.deepEqual(cleared.errors, []);
    assert.equal(cleared.root.props.children[1].props.text, "Choose a date");
    stream.push(programs.Timer);
    assert.deepEqual(stream.finish().state, { $seconds: 10 });
    stream.setState("$seconds", 0);
    assert.equal(stream.finish().root.props.children[1].props.text, "Tea is ready");
  } finally {
    stream.free();
    library.free();
  }
});
