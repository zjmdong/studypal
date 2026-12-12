"use strict";
// Two cards above the memories: how many there are over 30 days, and the state of the memory
// engine. Every number comes from the backend; one it does not give is shown as a dash.
const growthDays = 30;
function svgNode(box, css, html) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", box);
  svg.setAttribute("class", css);
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML = html;
  return svg;
}
// Counts up when the board opens, not after every change to a memory.
function countUp(node, value, moving) {
  const show = (n) => (node.textContent = n.toLocaleString("en-US"));
  show(value);
  if (!moving || reduceMotion() || !value) return node;
  const began = performance.now();
  requestAnimationFrame(function tick(now) {
    const part = Math.min(1, Math.max(0, now - began) / 700);
    show(Math.round(value * (1 - (1 - part) ** 3)));
    if (part < 1) requestAnimationFrame(tick);
  });
  return node;
}
// Without statistics from the backend, the list itself says when each memory was made.
function growthOf(notes) {
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  return Array.from({ length: growthDays }, (_, i) => {
    const end = new Date(today);
    end.setDate(end.getDate() - (growthDays - 2 - i));
    return notes.filter((n) => n.created_at < end.getTime()).length;
  });
}
function growthCard(notes, stats, moving) {
  const series = stats?.growth?.length === growthDays ? stats.growth : growthOf(notes), total = notes.length;
  const day = (i) => {
    const date = new Date();
    date.setDate(date.getDate() - (growthDays - 1 - i));
    return dayText(date.getTime());
  };
  const top = Math.max(4, ...series) * 1.12, x = (i) => (i / (growthDays - 1)) * 300, y = (n) => 80 - (n / top) * 76;
  const line = series.map((n, i) => `${i ? "L" : "M"}${x(i).toFixed(1)} ${y(n).toFixed(1)}`).join("");
  const svg = svgNode("0 0 300 80", "growth", `<path class="area" d="${line}L300 80L0 80Z"/><path class="line" d="${line}"/>`);
  svg.setAttribute("preserveAspectRatio", "none");
  const dot = el("i", { class: "growth-dot" }), rule = el("i", { class: "growth-rule" }), tip = el("span", { class: "growth-tip" });
  const plot = el("div", {
    class: "growth-plot", role: "img",
    "aria-label": tr("近 30 天，记忆从 {from} 条增加到 {to} 条", { from: series[0], to: series.at(-1) }),
  }, svg, rule, dot, tip);
  const show = (i, hover) => {
    const left = (i / (growthDays - 1)) * 100;
    dot.style.left = rule.style.left = left + "%";
    dot.style.top = (y(series[i]) / 80) * 100 + "%";
    plot.classList.toggle("hover", hover);
    tip.textContent = day(i) + " · " + tr("{n} 条", { n: series[i] });
    tip.style.left = Math.min(82, Math.max(18, left)) + "%";
  };
  show(growthDays - 1, false);
  plot.onpointermove = (e) => {
    const box = plot.getBoundingClientRect();
    show(Math.max(0, Math.min(growthDays - 1, Math.round(((e.clientX - box.left) / box.width) * (growthDays - 1)))), true);
  };
  plot.onpointerleave = () => show(growthDays - 1, false);
  const week = stats?.week ?? notes.filter((n) => n.created_at > Date.now() - 7 * 86400000).length;
  return el("section", { class: "card grow-card", "aria-label": tr("小派记住了") },
    el("header", {}, el("h2", { text: tr("小派记住了") }), week > 0 && el("span", { class: "up", text: tr("近 7 天 +{n}", { n: week }) })),
    el("p", { class: "figure" }, countUp(el("b"), total, moving), " " + tr("条关于你的事"),
      stats?.conversations > 0 && el("small", { text: tr("来自 {n} 个对话", { n: stats.conversations }) })),
    plot, el("footer", {}, el("span", { text: day(0) }), el("span", { text: tr("今天") })));
}

// The stored vectors, reduced to three dimensions by the backend, slowly turning. Every few
// seconds one lights up with its neighbours. Without vectors, a still grey field.
function vectorCloud(points, active) {
  const canvas = el("canvas", { class: "cloud", "aria-hidden": "true" }), pen = canvas.getContext("2d"), blank = !points.length;
  if (blank) {
    let seed = 11;
    const random = () => ((seed = (seed * 16807) % 2147483647) / 2147483647) * 2 - 1;
    points = Array.from({ length: 90 }, () => [random(), random(), random(), false]);
  }
  const near = (i) => points
    .map((p, j) => [(p[0] - points[i][0]) ** 2 + (p[1] - points[i][1]) ** 2 + (p[2] - points[i][2]) ** 2, j])
    .sort((a, b) => a[0] - b[0]).slice(1, 7).map(([, j]) => j);
  let width = 0, height = 0, picked = -1, links = [];
  const draw = (ms) => {
    const css = getComputedStyle(canvas);
    const [blue, orange, gray] = ["--sp-brand", "--sp-point", "--sp-control-edge"].map((name) => css.getPropertyValue(name));
    const s = ms / 1000, turn = s * 0.22, tilt = 0.35 + Math.sin(s * 0.17) * 0.3, zoom = 1 + Math.sin(s * 0.31) * 0.3;
    const radius = Math.min(width * 0.42, height * 0.52) * zoom;
    const [ct, st, cl, sl] = [Math.cos(turn), Math.sin(turn), Math.cos(tilt), Math.sin(tilt)];
    const at = points.map(([x, y, z]) => {
      const a = x * ct + z * st, b = z * ct - x * st, v = y * cl - b * sl, scale = 2.6 / (2.6 + y * sl + b * cl);
      return [width * 0.56 + a * scale * radius, height / 2 + v * scale * radius, scale];
    });
    pen.clearRect(0, 0, width, height);
    const beat = s / 4.2, part = beat % 1, glow = blank ? 0 : Math.max(0, Math.min(1, part * 5, (0.85 - part) * 5));
    const next = (Math.floor(beat) * 37) % points.length;
    if (next !== picked) {
      picked = next;
      links = near(picked);
    }
    if (glow) {
      pen.strokeStyle = blue;
      pen.lineWidth = 1;
      pen.globalAlpha = glow * 0.55;
      pen.beginPath();
      for (const j of links) {
        pen.moveTo(at[picked][0], at[picked][1]);
        pen.lineTo(at[j][0], at[j][1]);
      }
      pen.stroke();
    }
    at.forEach(([x, y, scale], i) => {
      const fresh = points[i][3], hot = glow && (i === picked || links.includes(i));
      pen.globalAlpha = blank ? 0.22 : fresh || hot ? 1 : Math.max(0.14, Math.min(0.85, (scale - 0.66) * 1.25));
      pen.fillStyle = blank ? gray : fresh ? orange : blue;
      pen.beginPath();
      pen.arc(x, y, (fresh ? 1.9 : 1.25) * scale * scale * (0.8 + zoom * 0.2) + (i === picked ? glow * 2.2 : hot ? glow * 0.7 : 0), 0, 7);
      pen.fill();
    });
    pen.globalAlpha = 1;
  };
  // Stands still with memory off or reduced motion, and ends when the card leaves the page.
  // Animation frames stop on their own in a hidden window.
  const still = () => blank || !active || reduceMotion();
  const tick = (ms) => {
    if (!canvas.isConnected) return;
    if (still()) {
      setTimeout(() => requestAnimationFrame(tick), 1000);
      return;
    }
    draw(ms);
    requestAnimationFrame(tick);
  };
  new ResizeObserver(() => {
    const ratio = Math.min(devicePixelRatio, 2), first = !width;
    width = canvas.clientWidth;
    height = canvas.clientHeight;
    if (!width) return;
    canvas.width = width * ratio;
    canvas.height = height * ratio;
    pen.setTransform(ratio, 0, 0, ratio, 0, 0);
    draw(still() ? 6000 : performance.now());
    if (first) requestAnimationFrame(tick);
  }).observe(canvas);
  return canvas;
}
// Nothing is shown once the model is there, or while memory is off.
function paintModel(model, on) {
  const node = id("memory-model"), state = on && model?.state;
  if (!node) return;
  node.replaceChildren();
  node.title = "";
  if (state === "downloading") {
    const size = { got: bytesText(model.received), all: bytesText(model.total) };
    node.textContent = tr("正在准备 {n}%", { n: Math.floor((model.received / model.total) * 100) });
    node.title = tr("正在下载记忆模型（{got} / {all}）。下好之前也能用，只是找得没那么准。", size);
  } else if (state === "failed") {
    const retry = el("button", { type: "button", class: "link", title: tr("记忆模型未能下载或校验，请检查网络和磁盘空间后重试。"), onclick: () =>
      invoke("prepare_memory_model").catch(() => {}) }, icon("alert"), el("span", { text: tr("没有下载成功，重试") }));
    node.append(retry);
  }
}
function engineCard(stats, points, active, moving) {
  const value = (n, text) => (Number.isFinite(n) ? text(n) : "—");
  const cell = (name, node) => el("div", {}, el("dt", { text: tr(name) }), el("dd", {}, node));
  const total = el("b", { text: "—" });
  if (Number.isFinite(stats?.vectors)) countUp(total, stats.vectors, moving);
  return el("section", { class: "card vault-card" + (active ? "" : " paused"), "aria-label": tr("记忆库") },
    vectorCloud(points, active),
    el("header", {}, el("h2", { text: tr("记忆库") }), el("span", { id: "memory-model" })),
    el("dl", {},
      cell("向量条目", total),
      cell("今日入库", el("b", { class: stats?.today > 0 && "new", text: value(stats?.today, (n) => (n > 0 ? "+" : "") + n) })),
      cell("检索耗时", el("b", { text: value(stats?.search_ms, (n) => tr("{n} 毫秒", { n: Math.max(1, Math.round(n)) })) })),
      cell("数据库", el("b", { text: value(stats?.db_bytes, bytesText) }))));
}
