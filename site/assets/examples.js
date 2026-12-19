import { loadGenui } from "./index.js";
import { draw } from "./components.js";

// Keep the edited control in place for typing, pointer capture and native date pickers.
// These demos keep the same layout while a field changes.
function refresh(current, next, input) {
  if (current === input || current.isEqualNode(next)) return;
  if (!current.contains(input)) {
    current.replaceWith(next);
    return;
  }
  const replacements = [...next.childNodes];
  replacements.forEach((child, i) => refresh(current.childNodes[i], child, input));
}

function example(demo, { genui, library, groups, programs, addCopy }) {
  const preview = demo.querySelector(".preview");
  const source = demo.querySelector(".source code");
  const json = demo.querySelector(".json code");
  const tabs = demo.querySelectorAll("[data-panel]");
  for (const tab of tabs) {
    tab.onclick = () => {
      for (const other of tabs) {
        other.setAttribute("aria-pressed", tab === other);
        demo.querySelector("." + other.dataset.panel).hidden = tab !== other;
      }
    };
  }

  const modal = document.querySelector("#expanded");
  const expand = demo.querySelector(".expand-demo");
  expand.onclick = () => {
    if (modal.open) return modal.close();
    const spot = document.createComment("example");
    demo.replaceWith(spot);
    modal.append(demo);
    expand.title = "Close example";
    expand.setAttribute("aria-label", expand.title);
    modal.onclose = () => {
      spot.replaceWith(demo);
      expand.title = "Expand example";
      expand.setAttribute("aria-label", expand.title);
      expand.focus({ preventScroll: true });
    };
    modal.showModal();
    expand.focus();
  };

  const picker = demo.querySelector(".picker select");
  const resetButton = demo.querySelector(".reset-demo");
  const stream = library.stream();
  let interval;
  const timer = {
    get running() { return interval !== undefined; },
    stop() {
      clearInterval(interval);
      interval = undefined;
    },
    toggle(key) {
      if (timer.running) timer.stop();
      else {
        const end = Date.now() + host.state[key] * 1000;
        interval = setInterval(() => {
          const seconds = Math.max(0, Math.ceil((end - Date.now()) / 1000));
          if (!seconds) timer.stop();
          host.set(key, seconds);
        }, 1000);
      }
      render();
    },
  };
  const host = {
    timer, addCopy, reset,
    validate: (value, rules) => genui.validate(value, rules),
    set(key, value, input) {
      stream.setState(key, value);
      render(input);
    },
    dispatch(path) {
      stream.dispatch(path);
      render();
    },
  };

  function render(input) {
    const frame = stream.finish();
    host.state = frame.state;
    const next = draw(frame.root, host);
    if (input) refresh(preview.firstChild, next, input);
    else {
      const focus = [...preview.querySelectorAll("input, button")].indexOf(document.activeElement);
      preview.replaceChildren(next);
      if (focus >= 0) preview.querySelectorAll("input, button")[focus]?.focus({ preventScroll: true });
    }
    json.textContent = JSON.stringify(frame, null, 2);
  }

  function reset() {
    timer.stop();
    source.textContent = programs[demo.dataset.example];
    // A push after finish starts a fresh reply and clears its state.
    stream.push(source.textContent);
    render();
  }
  if (picker) {
    for (const { name, components } of groups) {
      const group = document.createElement("optgroup");
      group.label = name;
      for (const component of components) group.append(new Option(component, component));
      picker.append(group);
    }
    picker.value = demo.dataset.example;
    picker.onchange = () => {
      demo.dataset.example = picker.value;
      reset();
    };
  }
  resetButton.onclick = reset;
  try {
    reset();
  } catch (error) {
    stream.free();
    throw error;
  }
  return () => { timer.stop(); stream.free(); };
}

export async function mount(addCopy) {
  const demos = document.querySelectorAll(".demo");
  let resources;
  try {
    const [genui, spec, programs] = await Promise.all([
      fetch("assets/genui_ffi.wasm").then(r => r.arrayBuffer()).then(loadGenui),
      fetch("libraries/intelligent-ui.json").then(r => r.json()),
      fetch("assets/examples.json").then(r => r.json()),
    ]);
    resources = { genui, library: genui.library(spec), groups: spec.componentGroups, programs, addCopy };
  } catch (error) {
    console.error(error);
    for (const demo of demos) {
      demo.querySelector(".preview").textContent = "Preview unavailable. Reload with WebAssembly enabled.";
    }
    return;
  }
  const cleanups = [];
  for (const demo of demos) {
    try {
      cleanups.push(example(demo, resources));
    } catch (error) {
      console.error(error);
      demo.querySelector(".preview").textContent = "Unable to render this example.";
    }
  }
  addEventListener("pagehide", event => {
    if (event.persisted) return;
    for (const cleanup of cleanups) cleanup();
    resources.library.free();
  });
}
