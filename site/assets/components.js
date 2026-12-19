// These fixed programs ship with the docs. Support only the views and props they use.
function el(type, name, text) {
  const node = document.createElement(type);
  node.className = name;
  if (text !== undefined) node.textContent = text;
  return node;
}

function chart({ data, x, series: [key] }) {
  const plot = el("div", "plot");
  const max = Math.max(...data.map(d => d[key]));
  for (const item of data) {
    const col = el("div", "bar-col");
    const bar = el("div", "bar-fill");
    bar.style.height = 90 * item[key] / max + "px";
    col.append(el("span", "", item[key]), bar, el("span", "", item[x]));
    plot.append(col);
  }
  return plot;
}

// SVG tag and attribute names come from this list. Paint never accepts a URL.
const shapes = {
  Svg: ["svg", "viewBox"], G: ["g", "transform"],
  Circle: ["circle", "cx", "cy", "r"], Ellipse: ["ellipse", "cx", "cy", "rx", "ry"],
  Rect: ["rect", "x", "y", "width", "height", "rx"], Line: ["line", "x1", "y1", "x2", "y2"],
  Path: ["path", "d"], Polygon: ["polygon", "points"], Polyline: ["polyline", "points"],
  SvgText: ["text", "x", "y"],
};

function paint(value) {
  return ["chart1", "chart2", "warning", "ink", "surface"].includes(value)
    ? "var(--" + value + ")" : "none";
}

function svg({ type, props: p }) {
  const [tag, ...attrs] = shapes[type];
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  node.setAttribute("class", type);
  for (const attr of attrs) if (p[attr] != null) node.setAttribute(attr, p[attr]);
  if (p.opacity != null) node.setAttribute("opacity", p.opacity);
  if (type === "Svg") {
    node.setAttribute("role", "img");
    node.setAttribute("aria-label", p.label);
  }
  if (type === "Svg" || type === "G") {
    for (const child of p.children) node.append(svg(child));
    return node;
  }
  if (type === "SvgText") {
    node.textContent = p.text;
    node.setAttribute("font-size", p.size ?? 14);
    node.setAttribute("text-anchor", p.anchor ?? "start");
    if (p.weight === "semibold") node.setAttribute("font-weight", 600);
  }
  node.setAttribute("fill", paint(p.fill ?? (p.stroke ? "none" : "ink")));
  if (p.stroke) {
    node.setAttribute("stroke", paint(p.stroke));
    node.setAttribute("stroke-width", p.strokeWidth ?? 2);
  }
  return node;
}

function markdown(node, text) {
  for (const block of text.split("\n\n")) {
    if (block.startsWith("- ")) {
      const list = el("ul", "");
      for (const line of block.split("\n")) list.append(el("li", "", line.slice(2)));
      node.append(list);
    } else {
      const line = block.startsWith("## ") ? el("div", "Title") : el("p", "");
      block.replace(/^## /, "").split("**").forEach((chunk, i) =>
        line.append(i % 2 ? el("strong", "", chunk) : chunk));
      node.append(line);
    }
  }
}

function field(node, type, p, { state, set, validate }) {
  const key = (p.value ?? p.checked).$binding;
  const val = state[key];
  const label = el("label", "field");
  const input = el(type === "TextArea" ? "textarea" : type === "Select" ? "select" : "input", "");
  if (type === "Checkbox") {
    input.type = "checkbox";
    input.checked = val;
    label.append(input, el("span", "", p.label));
  } else if (type === "Slider") {
    Object.assign(input, { type: "range", min: p.min, max: p.max, step: p.step, value: val });
    label.append(p.label + " · " + val + (p.unit ?? ""), input);
  } else {
    if (type === "Select") {
      for (const opt of p.options) input.add(new Option(opt, opt));
    } else if (type === "TextArea") input.rows = p.rows;
    else input.type = type === "DatePicker" ? "date" : "text";
    input.placeholder = p.placeholder ?? "";
    input.value = val;
    label.append(p.label, input);
  }
  input.name = key;
  const error = el("small", "field-error");
  error.setAttribute("role", "alert");
  if (p.rules) {
    input.onblur = () => {
      const result = validate(input.value, p.rules);
      error.textContent = result.result === "valid" ? "" : "Enter a valid email address.";
      input.setAttribute("aria-invalid", Boolean(error.textContent));
    };
  }
  input.oninput = () => {
    error.textContent = "";
    input.removeAttribute("aria-invalid");
    const value = type === "Slider" ? input.valueAsNumber : type === "Checkbox" ? input.checked : input.value;
    set(key, value, input);
  };
  node.append(label, error);
}

function table(node, p, child) {
  const table = el("table", "");
  const header = table.createTHead().insertRow();
  for (const col of p.columns) header.append(el("th", "", col));
  const body = table.createTBody();
  p.rows.forEach((row, i) => {
    const tr = body.insertRow();
    row.forEach((cell, j) => {
      const td = tr.insertCell();
      if (typeof cell === "number") td.style.textAlign = "right";
      td.append(child(cell, "rows/" + i + "/" + j));
    });
  });
  node.append(table);
}

export function draw(value, host, path = "") {
  if (typeof value !== "object") return String(value);
  const { type, props: p } = value;
  const { state, set, dispatch, timer } = host;
  const child = (item, field) => draw(item, host, path + "/props/" + field);
  const children = parent => p.children.forEach((item, i) => parent.append(child(item, "children/" + i)));
  const node = el(type === "Form" ? "form" : "div", type);
  switch (type) {
    case "Card":
    case "Col":
    case "Box":
    case "Grid":
    case "Carousel":
    case "Row":
      node.style.gap = (p.gap ?? 3) * 4 + "px";
      if (p.align) node.style.alignItems = p.align;
      if (p.justify) node.style.justifyContent = p.justify === "between" ? "space-between" : p.justify;
      if (p.wrap) node.style.flexWrap = "wrap";
      if (p.padding) node.style.padding = p.padding * 4 + "px";
      if (p.background) node.dataset.color = p.background;
      if (p.border) node.style.border = "1px solid var(--line)";
      if (type === "Grid") node.style.gridTemplateColumns = "repeat(auto-fit,minmax(" + p.minChildWidth + "px,1fr))";
      if (type === "Carousel") {
        node.style.setProperty("--item-width", p.itemWidth + "px");
        node.tabIndex = 0;
        node.setAttribute("aria-label", "Scroll through the itinerary");
      }
      children(node);
      break;
    case "Divider":
    case "Spacer":
      break;
    case "Caption":
    case "Label":
    case "Badge":
    case "Text":
    case "Title":
      node.textContent = p.text;
      if (p.size) node.dataset.size = p.size;
      if (p.color) node.dataset.color = p.color;
      if (p.weight === "semibold") node.style.fontWeight = 600;
      break;
    case "Icon":
      node.dataset.name = p.name;
      node.dataset.size = p.size ?? "md";
      node.setAttribute("role", "img");
      node.setAttribute("aria-label", p.name.replace("-", " "));
      break;
    case "Chart":
      node.append(chart(p));
      break;
    case "Table":
      table(node, p, child);
      break;
    case "Svg":
      return svg(value);
    case "Link": {
      const link = el("a", "", p.text);
      if (p.url === "quickstart.html") {
        link.href = p.url;
        link.target = "_blank";
        link.rel = "noopener";
      }
      node.append(link);
      break;
    }
    case "Image": {
      const img = el("img", "");
      img.alt = p.alt;
      if (p.src === "assets/pipeline.svg") img.src = p.src;
      img.style.aspectRatio = p.aspectRatio;
      node.append(img);
      break;
    }
    case "List": {
      const list = el(p.marker === "number" ? "ol" : "ul", "");
      if (p.timeline) list.className = "timeline";
      p.items.forEach((item, i) => {
        const li = el("li", "");
        li.append(child(item, "items/" + i));
        list.append(li);
      });
      node.append(list);
      break;
    }
    case "ListItem":
      node.append(el("strong", "", p.title), el("div", "Caption", p.description));
      break;
    case "Markdown":
      markdown(node, p.text);
      break;
    case "Quote":
      node.append(el("blockquote", "", p.text), el("cite", "Caption", p.cite));
      break;
    case "Code": {
      const pre = el("pre", "");
      pre.append(el("code", "", p.code));
      node.append(el("div", "Caption", p.language), pre);
      host.addCopy(pre);
      break;
    }
    case "Math":
      for (const part of p.tex.split(/(\^\d+)/)) {
        node.append(part.startsWith("^") ? el("sup", "", part.slice(1)) : part);
      }
      break;
    case "Popover": {
      const details = el("details", "");
      details.append(el("summary", "", p.trigger));
      p.content.forEach((item, i) => details.append(child(item, "content/" + i)));
      details.onkeydown = e => { if (e.key === "Escape") details.open = false; };
      node.append(details);
      break;
    }
    case "SegmentedControl":
      for (const option of p.options) {
        const button = el("button", "segment", option);
        button.setAttribute("aria-pressed", state[p.value.$binding] === option);
        button.onclick = () => set(p.value.$binding, option);
        node.append(button);
      }
      if (p.block) node.dataset.block = "true";
      break;
    case "RadioGroup": {
      const group = el("fieldset", "");
      group.append(el("legend", "", p.label));
      for (const opt of p.options) {
        const label = el("label", "field");
        const radio = el("input", "");
        Object.assign(radio, { type: "radio", name: p.value.$binding, value: opt, checked: state[p.value.$binding] === opt });
        radio.onchange = () => set(p.value.$binding, opt);
        label.append(radio, opt);
        group.append(label);
      }
      node.append(group);
      break;
    }
    case "Slider":
    case "Checkbox":
    case "DatePicker":
    case "Select":
    case "Input":
    case "TextArea":
      field(node, type, p, host);
      break;
    case "Form":
      children(node);
      node.onsubmit = event => {
        event.preventDefault();
        const input = node.querySelector("input");
        input.onblur();
        if (input.getAttribute("aria-invalid") === "true") input.focus();
        else dispatch(event.submitter.dataset.action);
      };
      break;
    case "Timer": {
      const seconds = state[p.seconds.$binding];
      const toggle = el("button", "solid", timer.running ? "Pause" : "Start");
      toggle.disabled = seconds <= 0;
      toggle.onclick = () => timer.toggle(p.seconds.$binding);
      const reset = el("button", "outline", "Reset");
      reset.onclick = host.reset;
      node.append(el("div", "Label", p.label), el("div", "Title", seconds + " s"), toggle, reset);
      break;
    }
    case "Button":
    case "IconButton":
    case "Pressable": {
      const button = el("button", p.variant || "solid");
      if (type === "Pressable") {
        children(button);
        button.setAttribute("aria-pressed", p.selected);
        button.style.padding = p.padding * 4 + "px";
      } else if (type === "IconButton") {
        button.textContent = p.icon === "plus" ? "+" : "−";
        button.setAttribute("aria-label", p.label);
      } else button.textContent = p.label;
      button.disabled = Boolean(p.disabled);
      button.dataset.action = path + "/props/action";
      button.onclick = () => { if (!button.form) dispatch(button.dataset.action); };
      node.append(button);
      break;
    }
    case "Flashcard": {
      const button = el("button", "", p.front);
      button.setAttribute("aria-pressed", "false");
      button.onclick = () => {
        const flip = button.getAttribute("aria-pressed") === "false";
        button.textContent = flip ? p.back : p.front;
        button.setAttribute("aria-pressed", flip);
      };
      node.append(button, el("div", "Caption", p.hint));
      break;
    }
    case "Celebration":
      if (p.when) {
        for (let i = 0; i < 24; i++) {
          const piece = el("i", "");
          piece.style.setProperty("--angle", i * 15 + "deg");
          node.append(piece);
        }
      }
      break;
    default:
      throw new Error("Unsupported example node " + type);
  }
  return node;
}
