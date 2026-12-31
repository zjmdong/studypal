"use strict";
// Markdown and formulas for the native interface. The parser is the one the web interface
// uses. A reply becomes a list of blocks that Swift turns into native text; formulas are
// drawn here and passed on as pictures.
const formulas = new Map();
const sheet = document.getElementById("sheet");

function formula(node, display) {
  const tex = node.querySelector('annotation[encoding="application/x-tex"]')?.textContent.trim() ?? node.textContent;
  const key = (display ? "D" : "I") + tex;
  if (!formulas.has(key)) formulas.set(key, node.outerHTML);
  return key;
}
// Text gathers in `runs`; a display formula ends the paragraph it stands in.
function inline(node, style, runs, breakOut) {
  for (const child of node.childNodes) {
    if (child.nodeType === Node.TEXT_NODE) {
      const parts = style.c ? [child.data] : child.data.split(/==([^=\n]+?)==/);
      parts.forEach((t, i) => {
        if (t) runs.push({ ...style, t: style.c ? t : t.replace(/\n/g, " "), ...(i % 2 && { m: true }) });
      });
      continue;
    }
    if (child.nodeType !== Node.ELEMENT_NODE) continue;
    const display = child.matches(".katex-display") ? child : child.localName === "section" ? child.querySelector(".katex-display") : null;
    if (display) breakOut(formula(display, true));
    else if (child.matches(".katex")) runs.push({ ...style, f: formula(child, false) });
    else if (child.matches(".katex-error")) runs.push({ ...style, t: child.textContent, x: true });
    else if (child.localName === "br") {
      runs.push({ t: "\n" });
    } else {
      const add = { strong: { b: true }, b: { b: true }, em: { i: true }, i: { i: true }, s: { s: true }, del: { s: true },
        code: { c: true }, a: { a: child.getAttribute("href") } }[child.localName];
      inline(child, { ...style, ...add }, runs, breakOut);
    }
  }
}
function paragraph(node, kind) {
  const out = [], runs = [];
  const flush = () => {
    const line = runs.splice(0);
    if (line.at(-1)?.t === "\n") line.pop();
    if (line[0]?.t === "\n") line.shift();
    if (line.some((run) => run.f || run.t.trim())) out.push({ ...kind, r: line });
  };
  inline(node, {}, runs, (key) => {
    flush();
    out.push({ k: "math", f: key });
  });
  flush();
  return out;
}
const blockTags = new Set(["p", "ul", "ol", "pre", "blockquote", "table", "hr", "section", "h1", "h2", "h3", "h4", "h5", "h6"]);
function blocks(node) {
  const out = [];
  let loose = null;
  for (const child of [...node.childNodes]) {
    const tag = child.nodeType === Node.ELEMENT_NODE ? child.localName : "";
    if (!blockTags.has(tag)) {
      // A tight list item holds text directly.
      loose ||= document.createElement("div");
      loose.append(child);
      continue;
    }
    if (loose) out.push(...paragraph(loose, { k: "p" }));
    loose = null;
    if (tag === "p" || tag === "section") {
      const holder = tag === "p" ? child : document.createElement("div");
      if (tag === "section") holder.append(child);
      out.push(...paragraph(holder, { k: "p" }));
    } else if (tag[0] === "h" && tag !== "hr") out.push(...paragraph(child, { k: "h", n: Number(tag[1]) }));
    else if (tag === "hr") out.push({ k: "hr" });
    else if (tag === "pre") out.push({ k: "code", t: child.textContent.replace(/\n$/, "") });
    else if (tag === "blockquote") out.push({ k: "quote", b: blocks(child) });
    else if (tag === "table")
      out.push({ k: "table", rows: [...child.rows].map((row) => [...row.cells].map((cell) => ({
        head: cell.localName === "th", align: cell.style.textAlign || "left",
        r: paragraph(cell, { k: "p" }).flatMap((b) => b.r || [{ f: b.f }]),
      }))) });
    else
      out.push({ k: "list", n: tag === "ol" ? child.start : null, items: [...child.children].map(blocks) });
  }
  if (loose) out.push(...paragraph(loose, { k: "p" }));
  return out;
}
function parse(text) {
  const holder = document.createElement("div");
  renderRichText(holder, text);
  return JSON.stringify(blocks(holder));
}
// Lays the formulas out below each other. Sizes are in points at a text size of 16.
function draw(keys) {
  sheet.replaceChildren();
  let top = 8;
  const boxes = keys.map((key) => {
    const slot = document.createElement("span"), base = document.createElement("i");
    slot.className = "slot";
    slot.innerHTML = formulas.get(key) || "";
    const math = slot.querySelector(".katex"), line = slot.querySelector(".katex-html > .base:last-child");
    base.className = "base";
    (line || slot).append(base);
    slot.style.top = top + "px";
    sheet.append(slot);
    const box = math?.getBoundingClientRect() ?? slot.getBoundingClientRect();
    // Tall parts such as brackets reach outside the box of the line.
    let low = box.bottom, high = box.top, right = box.right;
    for (const part of slot.querySelectorAll(".katex-html .vlist > span, .katex-html .delimsizing, .katex-html svg, .katex-html .mord, .katex-html .mop")) {
      const r = part.getBoundingClientRect();
      if (!r.width || !r.height) continue;
      low = Math.max(low, r.bottom);
      high = Math.min(high, r.top);
      right = Math.max(right, r.right);
    }
    const shift = top - high;
    slot.style.top = top + shift + "px";
    const item = { x: box.left, y: top, w: right - box.left, h: low - high, depth: low - base.getBoundingClientRect().bottom + shift };
    top += item.h + 16;
    return item;
  });
  sheet.style.height = top + "px";
  return JSON.stringify(boxes);
}
// Every face is loaded up front: a formula drawn before its font arrives misses glyphs.
async function ready() {
  await Promise.all([...document.fonts].map((face) => face.load()));
  return document.fonts.size;
}
