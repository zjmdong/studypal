"use strict";
const iconPaths = {
  image: "M3 4h18v16H3zM3 16l5-5 4 4 4-6 5 6M8 7h.01",
  file: "M5 2h9l5 5v15H5zM14 2v6h5",
  more: "M5 12h.1M12 12h.1M19 12h.1",
  plus: "M12 5v14M5 12h14",
  panel: "M3 5h18v14H3zM9 5v14",
  settings:
    "m10 3-.5 2-2 .9-1.8-.7-2 3.4 1.5 1.4-.2 2 .2 2-1.5 1.4 2 3.4 1.8-.7 2 .9.5 2h4l.5-2 2-.9 1.8.7 2-3.4-1.5-1.4.2-2-.2-2 1.5-1.4-2-3.4-1.8.7-2-.9-.5-2zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  new: "M12 5H5v14h14v-7m-8 1 1-4 7-7 3 3-7 7Z",
  chevron: "m9 5 7 7-7 7",
  "camera-off": "m3 3 18 18M3 7v11h12v-3m0-5V6H7m9 5 5-4v11l-3-2",
  "mic-off":
    "M3 3l18 18M9 9v1a3 3 0 0 0 5 2m1-4V6a3 3 0 0 0-5-2M6 12a6 6 0 0 0 10 4m2-4c0 1-.2 1.7-.6 2.4M12 18v3m-3 0h6",
  time: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 6v6l4 2",
  trash: "M4 6h16M9 6V3h6v3M6 6l1 15h10l1-15",
  camera: "M3 6h12v12H3zM15 10l6-4v12l-6-4",
  mic: "M9 10V6a3 3 0 0 1 6 0v4a3 3 0 0 1-6 0Zm-3 2a6 6 0 0 0 12 0m-6 6v3m-3 0h6",
  live: "M3 10v4m4-8v12m5-15v18m5-14v10m4-7v4",
  end: "M3 12q9-8 18 0l-2 4-4-1v-3q-3-1-6 0v3l-4 1Z",
  pointing: "M9 13V4.5a1.5 1.5 0 0 1 3 0V11l1-1 2 .6 1.2-.5 3.2 1.5c.9.4 1.4 1.4 1.2 2.4l-1 6a2 2 0 0 1-2 1.5h-5a4 4 0 0 1-3.2-1.6l-5-6a1.5 1.5 0 0 1 2.2-2Z",
  "pointing-off": "M3 3l18 18M9 5.5v-1a1.5 1.5 0 0 1 3 0v4.1m3.1 2 1.1-.5 3.2 1.5c.9.4 1.4 1.4 1.2 2.4l-.5 3.1M9 12v1l-2.4-1.7a1.5 1.5 0 0 0-2.2 2l5 6a4 4 0 0 0 3.2 1.6h4.9",
  up: "M12 19V5m-6 6 6-6 6 6",
  stop: "M8.5 5.5h7a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3h-7a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3Z",
  book: "M12 6q-4-3-9-1v13q5-2 9 1 4-3 9-1V5q-5-2-9 1Zm0 0v13",
  path: "M4 5h10a4 4 0 0 1 0 8H9a3 3 0 1 0 0 6h10m-3-3 3 3-3 3",
  pen: "m4 16-1 5 5-1L20 8l-4-4Zm9-9 4 4",
  close: "m6 6 12 12M18 6 6 18",
  sliders: "M3 7h8m4 0h6M3 17h3m4 0h11M11 4v6M7 14v6",
  chat: "M4 4h16v12H9l-5 5Z",
  wave: "M3 10v4m4-7v10m5-14v18m5-16v14m4-9v4",
  key: "M14 4a5 5 0 1 1-1 9l-7 7H3v-4l7-7a5 5 0 0 1 4-5Zm2 3h.01",
  info: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 11v6m0-10h.01",
  refresh:
    "M20 7v5h-5M4 17v-5h5M5 9a7 7 0 0 1 12-4l3 4M4 15l3 4a7 7 0 0 0 12-4",
  volume: "M3 9h4l5-4v14l-5-4H3Zm13 0q3 3 0 6m2-9q6 6 0 12",
  "volume-off": "M3 3l18 18M3 9h4l5 5v5l-5-4H3Zm6.5-2.5L12 5v4m4 0q2 2 1.5 4m.5-7q4.5 4.5 2.3 9.5",
  eye: "M2 12q10-14 20 0-10 14-20 0Zm13 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
  check: "m4 12 5 5L20 6",
  bookmark: "M6 3h12v18l-6-4.5L6 21Z",
  down: "m6 9 6 6 6-6",
  minus: "M5 12h14",
  folder: "M3 5h6l2 3h10v11H3Z",
  search: "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0ZM15.5 15.5 21 21",
  pin: "M9 3h6l-.6 6 3.6 3.5V15H6v-2.5L9.6 9ZM12 15v6",
  archive: "M3 4h18v5H3zM5 9v11h14V9M10 13h4",
  download: "M12 4v11m-5-4.5 5 5 5-5M4 20h16",
  move: "M3 5h6l2 3h10v11H3ZM9 13.5h6m-2.5-2.5 2.5 2.5-2.5 2.5",
  back: "M15 5l-7 7 7 7",
  jump: "M4 4h16v12H9l-5 5ZM9 10h6m-2.5-2.5L15 10l-2.5 2.5",
  alert: "M12 3.5 21.5 20h-19ZM12 10v4.5m0 2.6h.01",
  out: "M11 5H3v14h18v-6M14 4h7v7M21 4l-9 9",
  restore: "M4 12a8 8 0 1 0 2.5-5.8L4 8.5M4 4v4.5h4.5",
};
function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const path = document.createElementNS(svg.namespaceURI, "path");
  svg.setAttribute("class", "ico");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  path.setAttribute("d", iconPaths[name]);
  svg.append(path);
  return svg;
}
document.querySelectorAll("[data-icon]").forEach((node) => {
  const svg = icon(node.dataset.icon);
  if (node.slot) svg.slot = node.slot;
  node.replaceWith(svg);
});

// Make `nodes` the children of `parent`, leaving the ones already in place alone.
function syncChildren(parent, nodes) {
  nodes.forEach((node, index) => {
    const existing = parent.children[index];
    if (existing !== node) parent.insertBefore(node, existing || null);
  });
  while (parent.children.length > nodes.length) parent.lastElementChild.remove();
}
// Build an element: `class` and `text`, on… handlers, then attributes. Empty children are skipped.
function el(tag, props = {}, ...kids) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else if (key.startsWith("on")) node[key] = value;
    else node.setAttribute(key, value === true ? "" : value);
  }
  node.append(...kids.flat().filter((kid) => kid || kid === 0));
  return node;
}
function slotted(node, slot) {
  node.setAttribute("slot", slot);
  return node;
}
function iconButton(glyph, label, onclick, css = "") {
  const button = el("md-icon-button", { class: ("icon-btn " + css).trim(), "aria-label": label, title: label, onclick }, icon(glyph));
  button.type = "button";
  return button;
}
function textButton(kind, label, onclick, glyph) {
  const button = el("md-" + kind + "-button", { onclick }, glyph && slotted(icon(glyph), "icon"), label);
  button.type = "button";
  return button;
}
// A small panel above its button. Native popovers close on Escape or an outside click.
function showPop(pop, anchor, align = "start") {
  pop.showPopover();
  const a = anchor.getBoundingClientRect(), box = pop.getBoundingClientRect(), edge = 12;
  const x = align === "end" ? a.right - box.width : a.left;
  pop.style.left = Math.max(edge, Math.min(x, innerWidth - box.width - edge)) + "px";
  pop.style.top = Math.max(edge, a.top - box.height - 8) + "px";
}
// The press that closes an open panel must not open it again on release.
function popOn(trigger, pop, open) {
  let closedAt = -Infinity;
  trigger.setAttribute("aria-haspopup", "dialog");
  trigger.setAttribute("aria-expanded", "false");
  pop.addEventListener("beforetoggle", (e) => {
    if (e.target !== pop) return;
    if (e.newState === "closed") closedAt = performance.now();
    trigger.setAttribute("aria-expanded", String(e.newState === "open"));
  });
  trigger.onclick = () => {
    if (performance.now() - closedAt > 250) open();
  };
  addEventListener("resize", () => pop.hidePopover());
}

function materialOption(label, value) {
  const option = document.createElement("md-select-option");
  option.value = value;
  option.displayText = label;
  const headline = document.createElement("span");
  headline.slot = "headline";
  headline.textContent = label;
  option.append(headline);
  return option;
}
function menuItem(name, glyph) {
  const item = document.createElement("md-menu-item");
  const label = document.createElement("span");
  label.slot = "headline";
  label.textContent = name;
  const image = icon(glyph);
  image.slot = "start";
  item.append(image, label);
  return item;
}
// One menu entry. `selected`, if given, shows or leaves room for a check mark.
function choice({ label, note, glyph, selected, disabled, danger, run }) {
  const item = el("md-menu-item", { class: danger && "danger", disabled, "aria-current": selected && "true", onclick: run },
    glyph && slotted(icon(glyph), "start"),
    el("span", { slot: "headline", text: label }),
    note && el("span", { slot: "supporting-text", text: note }),
    selected !== undefined && slotted(selected ? icon("check") : el("span", { class: "no-check" }), "end"));
  item.type = "button";
  return item;
}
// A menu filled each time it opens, so it always shows the current state.
function menuOn(trigger, menu, fill) {
  bindMenu(trigger, menu);
  trigger.onclick = () => {
    menu.quick = reduceMotion();
    if (!menu.open) menu.replaceChildren(...fill());
    menu.open = !menu.open;
  };
}
function moreMenu(label, fill, css = "") {
  const button = iconButton("more", label, null, "more-btn " + css), menu = el("md-menu");
  menuOn(button, menu, fill);
  return [button, menu];
}
function bindMenu(trigger, menu) {
  menu.quick = reduceMotion();
  menu.anchorElement = trigger;
  menu.positioning = "popover";
  trigger.setAttribute("aria-haspopup", "menu");
  trigger.setAttribute("aria-expanded", "false");
  trigger.onclick = () => {
    menu.open = !menu.open;
  };
  menu.addEventListener("opening", () =>
    trigger.setAttribute("aria-expanded", "true"),
  );
  menu.addEventListener("closing", () =>
    trigger.setAttribute("aria-expanded", "false"),
  );
}

function reduceMotion() {
  return (
    document.documentElement.dataset.motion === "reduce" ||
    matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}
