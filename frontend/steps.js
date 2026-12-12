"use strict";
// Thinking and tool calls, shown above a reply in the order they happened.
// `message.steps` is saved with the reply: states, times and page numbers only. Thinking
// text and file names stay in the view; a reopened chat reads them from the backend.
const stepViews = new WeakMap(),
  stepBoxes = new WeakMap();
let stepSerial = 0;
const wholeSeconds = (ms) => Math.max(1, Math.round(ms / 1000));
const toolGlyphs = {
  read_pdf: "file",
  read_turns: "chat",
  read_aloud: "volume",
  search_memory: "bookmark",
  remember: "bookmark",
  forget: "bookmark",
};
const toolTitles = {
  read_turns: "翻看之前的对话",
  read_aloud: "朗读课文",
  search_memory: "查找记忆",
  remember: "记下一件事",
  forget: "忘掉一件事",
};
// The backend sends a code and, for its own records, a Chinese sentence. Only these show.
const toolErrors = {
  page_out_of_range: "这份 PDF 只有 {total} 页，没有第 {page} 页。",
  too_many_pages: "一次最多读 {max} 页。",
  bad_pages: "页码写得不对。",
  file_missing: "附件已删除或找不到。",
  timeout: "用时太久，已经停下。",
  cancelled: "已停止。",
  denied: "这一轮不能用这个工具。",
  failed: "没能完成，可以再问一次。",
};

function stepView(step) {
  let view = stepViews.get(step);
  if (!view) stepViews.set(step, (view = { open: false, text: "", follow: true, began: performance.now() }));
  return view;
}
// A saved step can still say "run" if the app closed midway. Only the current reply runs.
function stepState(message, step) {
  return step.state === "run" && message !== pending?.message ? "stop" : step.state;
}
function stepMs(step) {
  return step.state === "run" ? performance.now() - stepView(step).began : step.ms || 0;
}
function secondsText(ms) {
  const s = ms / 1000;
  return tr("{n} 秒", { n: s < 1 ? s.toFixed(1) : s < 10 ? Math.round(s * 10) / 10 : Math.round(s) });
}

// Three dots that swell in turn while the model thinks.
function flowDots() {
  const svg = icon("plus");
  svg.classList.add("flow");
  svg.innerHTML = '<circle cx="3.6" cy="14" r="2.1"/><circle cx="10.8" cy="12.3" r="2.8"/><circle cx="19.6" cy="11" r="3.6"/>';
  return svg;
}
function toolTitle(step) {
  if (step.name === "read_pdf") {
    const file = stepView(step).file || "PDF", pages = step.args?.pages;
    return pages ? tr("读取 {file} 第 {pages} 页", { file, pages }) : tr("读取 {file}", { file });
  }
  return tr(toolTitles[step.name] || "使用工具");
}
function toolReason(step) {
  return tr(toolErrors[step.error?.code] || toolErrors.failed, step.error?.params || {});
}
function stepLabel(message, step) {
  if (step.type === "tool") return toolTitle(step);
  const state = stepState(message, step);
  if (state === "run") return tr("正在思考");
  if (state === "stop") return step.ms ? tr("思考了 {n} 秒，已停止", { n: wholeSeconds(step.ms) }) : tr("思考已停止");
  return tr("已思考 {n} 秒", { n: wholeSeconds(step.ms || 0) });
}

// Opening an earlier step keeps it in place instead of following the end of the chat.
function showOpened(message, node) {
  if (message === pending?.message) return;
  followLog = false;
  node.scrollIntoView({ block: "nearest" });
}
function stepNode(message, step) {
  const view = stepView(step);
  if (view.node && view.language === uiLanguage) {
    view.paint();
    return view.node;
  }
  clearInterval(view.timer);
  const bodyId = "step-" + ++stepSerial;
  const label = el("span", { class: "step-label" }),
    meta = el("span", { class: "step-meta" });
  const head = el("button", { type: "button", class: "step-head", "aria-controls": bodyId },
    step.type === "think" ? flowDots() : icon(toolGlyphs[step.name] || "sliders"), label, meta, icon("chevron"));
  const body = el("div", { class: "step-body", id: bodyId });
  view.node = el("div", { class: "step " + step.type }, head, body);
  view.language = uiLanguage;
  view.painted = null;
  let mark;
  const paintHead = () => {
    const state = stepState(message, step);
    view.node.dataset.state = state;
    label.textContent = stepLabel(message, step);
    if (step.type === "think") {
      meta.textContent = state === "run" ? tr("{n} 秒", { n: wholeSeconds(stepMs(step)) }) : "";
    } else if (mark !== state) {
      // An icon alone shows the state; its words are for screen readers.
      const [glyph, word] = {
        run: [el("i", { class: "spin" }), "进行中"],
        fail: [icon("close"), "没有成功"],
        stop: [icon("minus"), "已停止"],
      }[state] || [icon("check"), "已完成"];
      meta.replaceChildren(glyph, el("span", { class: "sr-only", text: tr(word) }));
    }
    mark = state;
    if (state !== "run") clearInterval(view.timer);
  };
  view.paint = () => {
    paintHead();
    head.setAttribute("aria-expanded", String(view.open));
    body.hidden = !view.open;
    if (!view.open) return;
    if (step.type === "tool") paintToolBody(message, step, body);
    else paintThought(message, step, body);
  };
  head.onclick = async () => {
    view.open = !view.open;
    view.follow = true;
    view.failed = false;
    view.paint();
    if (!view.open) return;
    showOpened(message, view.node);
    if (step.type === "think" && stepState(message, step) !== "run") body.scrollTop = 0;
    if (!view.loaded && !view.live) {
      await loadSteps(message);
      paintSteps(message);
    }
  };
  // While thinking, keep the last line in view until the student scrolls up.
  body.addEventListener("scroll", () => {
    view.follow = body.scrollHeight - body.clientHeight - body.scrollTop < 24;
  });
  if (step.type === "think" && stepState(message, step) === "run") view.timer = setInterval(paintHead, 1000);
  view.paint();
  return view.node;
}
function paintThought(message, step, body) {
  const view = stepView(step), running = stepState(message, step) === "run";
  const text = view.text.trim() ||
    (running ? "" : tr(view.live || view.loaded ? "这段思考没有保存下来。"
      : view.failed ? "暂时读不到。收起后再点开，会重新读取。" : "正在读取…"));
  if (view.painted === text) return;
  view.painted = text;
  body.classList.add("rich-text");
  renderRichText(body, text);
  if (running && view.follow) body.scrollTop = body.scrollHeight;
}
function paintToolBody(message, step, body) {
  const state = stepState(message, step), view = stepView(step), failed = state === "fail";
  const rows = [];
  if (step.name === "read_pdf" && view.file) rows.push(["文件", view.file]);
  if (step.args?.pages) rows.push(["页码", step.args.pages]);
  if (view.query) rows.push(["找什么", view.query]);
  rows.push(failed ? ["原因", toolReason(step)]
    : ["结果", tr(state === "run" ? "还没有结果" : state === "stop" ? "已停止" : "已完成")]);
  if (state === "done" || failed) rows.push(["用时", secondsText(step.ms || 0)]);
  body.replaceChildren(el("dl", {}, rows.map(([name, value]) =>
    el("div", { class: failed && name === "原因" ? "failed" : "" }, el("dt", { text: tr(name) }), el("dd", { text: value })))));
}

// Up to three steps are listed. More than that fold into one line, so a long run of
// tool calls does not push the answer away.
function paintSteps(message) {
  const steps = message.steps || [];
  let box = stepBoxes.get(message);
  if (!box) {
    box = el("div", { class: "steps", "aria-live": "off" });
    stepBoxes.set(message, box);
    // The title of a PDF step needs its file name, which is not saved with the message.
    if (steps.some((s) => s.name === "read_pdf" && !stepView(s).live))
      loadSteps(message).then(() => paintSteps(message));
  }
  const current = message === pending?.message, nodes = [];
  if (steps.length <= 3) nodes.push(...steps.map((s) => stepNode(message, s)));
  else {
    const folded = current ? steps.slice(0, -2) : steps;
    const tools = steps.filter((s) => s.type === "tool");
    const thought = steps.reduce((sum, s) => sum + (s.type === "think" ? s.ms || 0 : 0), 0);
    const text = current
      ? tr("前面 {n} 步已完成", { n: folded.length })
      : [thought && tr("已思考 {n} 秒", { n: wholeSeconds(thought) }),
         tools.length && tr("用了 {n} 次工具", { n: tools.length })].filter(Boolean).join(tr("，"));
    const key = [text, uiLanguage].join("\n");
    if (box.foldKey !== key) {
      box.foldKey = key;
      const button = el("button", { type: "button", class: "step-head" },
        thought ? flowDots() : icon("sliders"), el("span", { class: "step-label", text }),
        tools.some((s) => s.state === "fail") &&
          el("span", { class: "step-meta bad" }, icon("close"), el("span", { class: "sr-only", text: tr("有工具没有成功") })),
        icon("chevron"));
      button.onclick = () => {
        box.openAll = !box.openAll;
        paintSteps(message);
        if (box.openAll) showOpened(message, box);
      };
      const old = box.fold;
      box.fold = el("div", { class: "step fold" }, button);
      if (old?.contains(document.activeElement)) requestAnimationFrame(() => button.focus());
    }
    box.fold.firstChild.setAttribute("aria-expanded", String(!!box.openAll));
    nodes.push(box.fold);
    if (box.openAll) {
      box.inner ||= el("div", { class: "folded" });
      syncChildren(box.inner, folded.map((s) => stepNode(message, s)));
      nodes.push(box.inner);
    }
    if (current) nodes.push(...steps.slice(-2).map((s) => stepNode(message, s)));
  }
  box.hidden = !steps.length;
  syncChildren(box, nodes);
  return box;
}

// Thinking text and file names of a reopened reply. If the database has the thinking of a
// turn only in one piece, the saved length of each part cuts it up again. When reading
// fails, nothing counts as read: the next time a step is opened tries again.
function loadSteps(message) {
  const turnId = messageKeys.get(message)?.anchor;
  const thoughts = message.steps.filter((s) => s.type === "think");
  const box = stepBoxes.get(message) || {};
  return (box.loading ||= (async () => {
    const rows = await invoke("turn_steps", { turnId });
    if (rows.length === message.steps.length) {
      rows.forEach((row, i) => {
        const view = stepView(message.steps[i]);
        if (view.live) return;
        view.text = row.text || "";
        readToolFields(view, row);
      });
    } else if (thoughts.length) await cutThoughts();
    for (const step of message.steps) stepView(step).loaded = true;
  })().catch(() => {
    box.loading = null;
    for (const step of message.steps) stepView(step).failed = true;
  }));
  async function cutThoughts() {
    const { text } = await invoke("turn_reasoning", { turnId });
    const whole = thoughts.reduce((sum, s) => sum + (s.size || 0), 0) !== text.length;
    let at = 0;
    for (const step of thoughts) {
      const view = stepView(step), part = whole ? text : text.slice(at, at + step.size);
      at += step.size || 0;
      if (!view.live) view.text = part;
    }
  }
}
// Names the student should see but that are not saved with the message.
function readToolFields(view, d) {
  if (d.file) view.file = d.file;
  if (d.args?.query) view.query = d.args.query;
}

// Events of the running turn. The reply starts with its first step or its first sentence.
let stepPaint = 0;
function paintStepsSoon(message) {
  if (stepPaint) return;
  stepPaint = setTimeout(() => {
    stepPaint = 0;
    if (message === pending?.message) paintSteps(message);
  }, 80);
}
function addStep(step) {
  const message = replyMessage();
  (message.steps ||= []).push(step);
  stepView(step).live = true;
  persist();
  renderMessages();
}
function stepEvent(kind, d) {
  const steps = pending?.message?.steps || [];
  const thinking = steps.at(-1)?.type === "think" && steps.at(-1).state === "run" ? steps.at(-1) : null;
  if (kind === "reasoning") {
    if (!d.delta) return;
    if (!thinking) addStep({ type: "think", state: "run" });
    const step = thinking || pending.message.steps.at(-1);
    stepView(step).text += d.delta;
    paintStepsSoon(pending.message);
  } else if (kind === "reasoning_done") {
    if (!thinking) return;
    endStep(thinking, "done", d.ms);
    stepView(thinking).open = false;
    persist();
    renderMessages();
  } else if (kind === "tool_started") {
    if (thinking) endStep(thinking, "done");
    const step = { type: "tool", name: d.name, state: "run" }, view = stepView(step);
    let args = d.args;
    try { args ||= JSON.parse(d.args_preview || "{}"); } catch { args = {}; }
    if (args.pages) step.args = { pages: String(args.pages) };
    view.call = d.call_id;
    readToolFields(view, { ...d, args });
    status("正在使用工具");
    addStep(step);
  } else if (kind === "tool_finished") {
    const step = steps.find((s) => s.type === "tool" && s.state === "run" && stepView(s).call === d.call_id);
    if (!step) return;
    if (d.error) step.error = { code: d.error.code, params: d.error.params };
    endStep(step, d.ok ? "done" : d.error?.code === "cancelled" ? "stop" : "fail", d.ms);
    status("正在思考");
    persist();
    renderMessages();
  }
}
function endStep(step, state, ms) {
  const view = stepView(step);
  step.ms = Math.round(ms ?? performance.now() - view.began);
  step.state = state;
  if (step.type === "think") step.size = view.text.length;
  clearInterval(view.timer);
}
// The turn ended. Whatever still runs was cut off, unless the answer already started.
function settleSteps(message, state = "stop") {
  for (const step of message?.steps || []) if (step.state === "run") endStep(step, state);
}
