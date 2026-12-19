const $ = selector => document.querySelector(selector);
const theme = $("#theme");
theme.onclick = () => {
  const data = document.documentElement.dataset;
  data.theme = data.theme === "dark" ? "light" : "dark";
  try { localStorage.setItem("genui-theme", data.theme); } catch {}
};

const search = $("#search");
const input = $("#search input");
const results = $(".results");
let index;
let selected;
function showResults() {
  const query = input.value.trim().toLowerCase();
  const terms = query.split(/\s+/);
  const ranked = [];
  for (const entry of index) {
    if (!query && !entry.url.endsWith("#overview")) continue;
    const title = (entry.page + " " + entry.label).toLowerCase();
    const text = entry.body.toLowerCase();
    if (!terms.every(word => title.includes(word) || text.includes(word))) continue;
    let score = terms.reduce((n, word) => n + Number(title.includes(word)) * 4, 0);
    if (entry.label.toLowerCase() === query) score += 10;
    // C symbols also occur in many binding comparison tables.
    if (query.startsWith("genui_") && entry.url.startsWith("api.html#6")) score += 3;
    const match = terms.find(t => !title.includes(t));
    const start = match ? Math.max(0, text.indexOf(match) - 36) : 0;
    const excerpt = match ? entry.body.slice(start, start + 115) : "";
    ranked.push({ ...entry, score, excerpt });
  }
  results.replaceChildren();
  selected = 0;
  for (const { label, page, url, excerpt } of ranked.sort((a, b) => b.score - a.score).slice(0, 20)) {
    const a = document.createElement("a");
    a.href = url;
    a.textContent = label === page ? page : page + " / " + label;
    if (excerpt) {
      const detail = document.createElement("small");
      detail.textContent = excerpt;
      a.append(detail);
    }
    results.append(a);
  }
  if (results.firstChild) results.firstChild.classList.add("selected");
  else results.textContent = "No matching sections. Try a component or function name.";
  results.scrollTop = 0;
}

async function openSearch() {
  search.showModal();
  input.select();
  results.textContent = "Loading docs…";
  try {
    index ??= await fetch("search.json").then(r => r.json());
    showResults();
  } catch { results.textContent = "Could not load the search index. Reopen search to retry."; }
}

input.oninput = () => { if (index) showResults(); };
input.onkeydown = event => {
  const entries = results.querySelectorAll("a");
  if (event.key === "Enter") {
    event.preventDefault();
    entries[selected]?.click();
  }
  if (entries.length && ["ArrowUp", "ArrowDown"].includes(event.key)) {
    event.preventDefault();
    entries[selected].classList.remove("selected");
    selected = (selected + (event.key === "ArrowDown" ? 1 : -1) + entries.length) % entries.length;
    entries[selected].classList.add("selected");
    entries[selected].scrollIntoView({ block: "nearest" });
  }
};

document.addEventListener("keydown", event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    if (!$("dialog[open]")) openSearch();
  }
});
if (!/Mac|iPhone|iPad/.test(navigator.platform)) $("kbd").textContent = "Ctrl K";

for (const button of document.querySelectorAll("[data-dialog]")) {
  button.onclick = () => {
    const id = button.dataset.dialog;
    if (id === "search") return openSearch();
    const dialog = $("#" + id);
    dialog.querySelector("nav")?.remove();
    const nav = $(id === "contents" ? ".shell .outline" : ".shell .side");
    dialog.append(nav.cloneNode(true));
    dialog.showModal();
    dialog.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  };
}
for (const dialog of document.querySelectorAll("dialog")) {
  dialog.onclick = event => {
    if (event.target === dialog || event.target.closest("a")) dialog.close();
  };
}

const links = [...document.querySelectorAll("aside .outline a")];
const headings = links.map(a => document.getElementById(a.hash.slice(1)));
function updateOutline() {
  const atBottom = window.scrollY + innerHeight >= document.documentElement.scrollHeight - 2;
  const threshold = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) + 12;
  const current = atBottom ? links.at(-1) :
    links[headings.findLastIndex(h => h.getBoundingClientRect().top <= threshold)] ?? links[0];
  if (current.hasAttribute("aria-current")) return;
  $("aside [aria-current]")?.removeAttribute("aria-current");
  current.setAttribute("aria-current", "location");
  const nav = current.closest("aside");
  const top = current.getBoundingClientRect().top - nav.getBoundingClientRect().top;
  if (top < 0 || top + current.offsetHeight > nav.clientHeight) {
    nav.scrollTop += top - nav.clientHeight / 3;
  }
}
addEventListener("scroll", updateOutline, { passive: true });
addEventListener("resize", () => {
  // A section selected while the sidebar was hidden may be far below its viewport.
  $("aside [aria-current]")?.removeAttribute("aria-current");
  updateOutline();
});
updateOutline();

const side = $(".side");
side.scrollTop = Math.max(0, $(".side [aria-current]").offsetTop - side.clientHeight + 80);

const status = $("#status");
let timer;
async function copy(value, container) {
  const output = $("#expanded").open ? $("#expanded") : document.body;
  output.append(status);
  try {
    await navigator.clipboard.writeText(await value);
    status.textContent = "Copied to clipboard";
  } catch {
    window.getSelection().selectAllChildren(container);
    status.textContent = "Selected text. Use your device’s copy command.";
  }
  clearTimeout(timer);
  timer = setTimeout(() => { status.textContent = ""; }, 2000);
}
const page = $(".copy-page");
page.onclick = () => copy(fetch(page.dataset.markdown).then(r => {
  if (!r.ok) throw new Error();
  return r.text();
}), $("article"));

function addCopy(pre) {
  const wrap = document.createElement("div");
  wrap.className = "code-block";
  const button = document.createElement("button");
  button.title = "Copy code";
  button.setAttribute("aria-label", "Copy code");
  button.append(page.querySelector("svg").cloneNode(true));
  button.onclick = () => copy(pre.textContent, pre);
  pre.replaceWith(wrap);
  wrap.append(pre, button);
}

document.querySelectorAll("pre").forEach(addCopy);
if ($(".demo")) {
  const target = document.getElementById(location.hash.slice(1));
  const { mount } = await import("./examples.js");
  await mount(addCopy);
  // Loading dozens of previews changes the position of deep links into the catalog.
  if (target?.matches("h2,h3") && location.hash === "#" + target.id) target.scrollIntoView();
  updateOutline();
}
