"use strict";
// Under the composer: tokens and cost of this chat, and how full its context is. Each opens
// its own panel. In the chat: the line that says older messages were summarized, or left out
// of one answer because the request was too long.
const contextParts = [
  ["history", "之前的问答"],
  ["summary", "较早内容的摘要"],
  ["memory", "小派记住的事"],
  ["scene", "当前纸面"],
  ["input", "这次的问题"],
  ["system", "辅导规则"],
  ["tools", "工具说明"],
];
const oneDecimal = (n) => n.toFixed(1).replace(/\.0$/, "");
// 71,200 tokens read as 7.1 万 in Chinese and 71.2K in English.
function tokenCount(n) {
  if (uiLanguage === "en")
    return n >= 1e6 ? oneDecimal(n / 1e6) + "M" : n >= 1e5 ? Math.round(n / 1000) + "K" : n >= 1000 ? oneDecimal(n / 1000) + "K" : String(n);
  return n >= 1e4 ? oneDecimal(n / 1e4) + " 万" : n.toLocaleString("en-US");
}
// The backend estimates the cost. An amount too small to show is never rounded to zero.
function moneyText({ amount, currency }, about = false) {
  const [sign, digits] = currency === "USD" ? ["$", 3] : ["¥", 2], least = 10 ** -digits;
  if (amount > 0 && amount < least) return tr("不到 {cost}", { cost: sign + least.toFixed(digits) });
  const cost = sign + amount.toFixed(digits);
  return about ? tr("约 {cost}", { cost }) : cost;
}
function addUsage(a, b) {
  if (!a || !b) return a || b;
  const sum = {};
  for (const key of ["input", "cache_hit", "output", "reasoning"]) sum[key] = (a[key] || 0) + (b[key] || 0);
  // A total is shown only if every part of it has a price, in the same currency.
  if (a.cost && b.cost && a.cost.currency === b.cost.currency)
    sum.cost = { amount: a.cost.amount + b.cost.amount, currency: a.cost.currency };
  return sum;
}

class ChatUsage {
  constructor() {
    this.request = 0;
    this.box = id("meter");
    this.usageButton = id("usage-open");
    this.contextButton = id("context-open");
    this.usagePanel = id("usage-panel");
    this.contextPanel = id("context-panel");
    this.fill = el("i");
    this.contextButton.append(el("span", { class: "capsule" }, this.fill));
    popOn(this.usageButton, this.usagePanel, () => {
      this.paintUsage();
      showPop(this.usagePanel, this.usageButton, "end");
    });
    popOn(this.contextButton, this.contextPanel, () => {
      this.paintContext();
      showPop(this.contextPanel, this.contextButton, "end");
    });
    listen("background_usage", ({ payload }) => {
      if (payload.conversation_id === current.id) this.load(true);
    });
    listen("compaction", ({ payload }) => this.compaction(payload));
    addEventListener("studypal-language", () => this.load(true));
    this.clear();
  }
  clear() {
    this.total = this.turn = this.context = null;
    this.running = this.reported = false;
    // `unreported`: a whole turn went by and the service never said what it used.
    this.unreported = false;
    this.compactions = [];
    this.paint();
  }
  async load(keep = false) {
    if (!keep) this.clear();
    const tag = ++this.request, chat = current.id;
    const ask = (command, args) => historyWork(() => invoke(command, { id: chat, ...args })).catch(() => null);
    const [total, context, compactions] = await Promise.all([
      ask("conversation_usage", { language: uiLanguage }),
      ask("conversation_context"),
      ask("conversation_compactions"),
    ]);
    if (tag !== this.request || chat !== current.id) return;
    this.total = total;
    if (!pending) {
      this.running = !total && !!this.turn; // The saved total has the last turn in it.
      if (context?.used) this.context = context;
    }
    for (const row of compactions || []) {
      const known = this.compactions.find((c) => c.id === row.id);
      if (known) known.after_turn = row.after_turn;
      else this.compactions.push({ ...row, state: "finished" });
    }
    this.paint();
    if (this.compactions.length) renderMessages();
  }
  // One request of the running turn. The saved total does not include this turn yet.
  add(d) {
    this.turn = this.turn?.id === d.turn_id
      ? { id: d.turn_id, ...addUsage(this.turn, d) }
      : { id: d.turn_id, ...d };
    this.running = this.reported = true;
    this.paint();
  }
  setContext(d) {
    if (d.conversation_id !== current.id) return;
    this.context = d;
    this.paint();
  }
  // The turn is in the database before the reply completes. A stopped one follows shortly.
  async finish(stopped = false) {
    const chat = current.id;
    if (!this.reported && !stopped) {
      this.unreported = true;
      this.turn = null;
    }
    this.reported = false;
    if (stopped) await new Promise((resolve) => setTimeout(resolve, 1500));
    if (chat === current.id && !pending) await this.load(true);
  }
  get all() {
    // A background receipt may refresh the total after this answer was stored but
    // before the completion event reaches the renderer. Never count it twice.
    if (!this.running || this.total?.last_turn_id === this.turn?.id) return this.total;
    const answer = addUsage(this.total?.answer, this.turn), background = this.total?.background;
    return { ...addUsage(answer, background), answer, background };
  }

  paint() {
    const { context, all } = this, unreported = this.unreported && !all;
    this.usageButton.hidden = !all && !unreported;
    this.contextButton.hidden = !context;
    this.box.hidden = this.usageButton.hidden && this.contextButton.hidden;
    if (all)
      this.usageButton.textContent = [tr("{n} token", { n: tokenCount(all.input + all.output) }),
        all.cost && moneyText(all.cost, true)].filter(Boolean).join(" · ");
    else this.usageButton.textContent = tr("未提供用量");
    this.usageButton.title = tr("这个对话的用量");
    if (context) {
      const ratio = Math.min(1, context.used / context.limit);
      this.fill.style.width = ratio * 100 + "%";
      this.contextButton.classList.toggle("high", context.used >= context.compact_at);
      this.contextButton.title = tr("上下文已用 {n}%", { n: Math.round(ratio * 100) });
      this.contextButton.setAttribute("aria-label", this.contextButton.title);
    }
    if (this.box.hidden) for (const panel of [this.usagePanel, this.contextPanel]) panel.hidePopover();
    if (this.usagePanel.matches(":popover-open")) this.paintUsage();
    if (this.contextPanel.matches(":popover-open") && context) this.paintContext();
  }
  head(panel, title) {
    panel.setAttribute("aria-label", title);
    return el("header", {}, el("h3", { text: title }), iconButton("close", tr("关闭"), () => panel.hidePopover()));
  }
  share(n) {
    const percent = (n / this.context.limit) * 100;
    return percent > 0 && percent < 0.1 ? "<0.1%" : oneDecimal(percent) + "%";
  }
  paintContext() {
    const { used, limit, window: size, compact_at: at, parts } = this.context, panel = this.contextPanel;
    const tokens = Object.fromEntries(parts.map((p) => [p.key, p.tokens]));
    const rows = contextParts.map(([key, name]) => [key, tr(name), tokens[key] || 0]).filter(([, , n]) => n > 0);
    const line = (key, name, n) => el("tr", { class: key === "free" ? "free" : "" },
      el("th", { scope: "row" }, el("i", { class: "swatch part-" + key }), name),
      el("td", { text: tokenCount(n) }), el("td", { text: this.share(n) }));
    const left = at - used, running = this.compactions.some((c) => c.state === "started" && c.kind !== "omitted");
    const total = tr("已用 {share}", { share: this.share(used) });
    panel.replaceChildren(
      this.head(panel, tr("上下文")),
      el("p", { class: "soft", text: tr("小派每次回答，都会把这个对话从头看一遍。") }),
      el("div", { class: "big" }, el("b", { text: total }), el("span", { text: tokenCount(used) + " / " + tokenCount(limit) })),
      el("div", { class: "bar-wrap" },
        el("div", { class: "stack-bar", role: "img", "aria-label": total }, rows.map(([key, name, n]) =>
          el("i", { class: "seg part-" + key, style: `width:${(n / limit) * 100}%`, title: [name, tokenCount(n), this.share(n)].join(" · ") }))),
        el("span", { class: "mark", style: `left:${(at / limit) * 100}%`, text: tr("{n}% 自动整理", { n: Math.round((at / limit) * 100) }) })),
      el("table", { class: "parts" }, el("tbody", {}, rows.map((row) => line(...row)), line("free", tr("剩余空间"), Math.max(0, limit - used)))),
      (running || left > 0) && el("p", { class: "soft", text: running ? tr("正在自动整理，你可以继续提问。")
        : tr("再用 {n} 就会自动整理，对话可以一直继续。", { n: tokenCount(left) }) }),
      size > 0 && models.model && el("p", { class: "window" },
        el("span", { text: tr("{name} 一次最多能看", { name: models.label(models.model) }) }), el("span", { text: tokenCount(size) })));
  }
  paintUsage() {
    const { all, turn } = this, panel = this.usagePanel, title = this.head(panel, tr("用量"));
    if (!all) {
      panel.replaceChildren(title, el("p", { class: "soft", text: tr("此服务未提供用量，所以这里没有数字。想了解用了多少，请到服务商的网站查看。") }));
      return;
    }
    // A reopened chat has only its total.
    const columns = turn ? [{ ...turn, answer: turn }, all] : [all];
    const part = (u) => u ? [tokenCount(u.input + u.output), u.cost && moneyText(u.cost)].filter(Boolean).join(" · ") : "—";
    const line = (css, name, get) => el("tr", { class: css }, el("th", { scope: "row", text: tr(name) }), columns.map((c) => el("td", { text: get(c) })));
    panel.replaceChildren(title,
      el("table", { class: "usage" },
        el("thead", {}, el("tr", {}, el("td"), turn && el("th", { scope: "col", text: tr("这一轮") }), el("th", { scope: "col", text: tr("整个对话") }))),
        el("tbody", {},
          line("", "小派读的", (u) => tokenCount(u.input)),
          line("sub", "其中读过的内容（更便宜）", (u) => tokenCount(u.cache_hit || 0)),
          line("", "小派写的", (u) => tokenCount(u.output)),
          !!all.reasoning && line("sub", "其中思考", (u) => tokenCount(u.reasoning || 0)),
          all.background && line("sub", uiLanguage === "en" ? "Q&A" : "问答", (u) => part(u.answer)),
          all.background && line("sub", uiLanguage === "en" ? "Summaries and memory" : "自动整理和记忆", (u) => part(u.background)),
          all.cost && line("cost", "估算费用", (u) => (u.cost ? moneyText(u.cost) : "—")))),
      el("p", { class: "soft", text: tr("数字的单位是 token，大约 1 个汉字算 1 个。") + (all.cost ? tr("费用是估算，以 DeepSeek 账单为准。") : "") }));
  }

  // Older messages are summarized, while answering goes on.
  compaction(d) {
    if (d.conversation_id !== current.id) return;
    const known = this.compactions.find((c) => c.id === d.id);
    if (known) Object.assign(known, d);
    else {
      // Summarizing before a question is sent belongs to the turn before it.
      const anchors = current.messages.map((m) => messageKeys.get(m)?.anchor), last = anchors.at(-1);
      const earlier = d.trigger === "before_send" && anchors.findLast((a) => a !== last);
      this.compactions.push({ ...d, after_turn: earlier || last });
    }
    this.paint();
    renderMessages();
    if (d.state === "finished") this.load(true);
  }
  // The lines that belong after the last message of a turn.
  rowsAfter(message, next) {
    if (!this.compactions.length) return [];
    const anchor = messageKeys.get(message)?.anchor;
    if (!anchor || (next && messageKeys.get(next)?.anchor === anchor)) return [];
    return this.compactions.filter((c) => c.after_turn === anchor).map((c) => this.compactRow(c));
  }
  compactRow(c) {
    if (!c.node) {
      const body = "compact-" + c.id;
      c.label = el("span");
      c.head = el("button", { type: "button", class: "compact-head", "aria-controls": body }, flipBook(), c.label);
      c.body = el("div", { class: "step-body", id: body });
      c.node = el("div", { class: "compact" }, c.head, c.body);
      c.head.onclick = () => {
        c.open = !c.open;
        this.compactRow(c);
        if (c.open) c.node.scrollIntoView({ block: "nearest" });
      };
    }
    const running = c.state === "started", failed = c.state === "failed", limit = this.context?.limit || 256000;
    const percent = (n) => oneDecimal((n / limit) * 100) + "%";
    c.node.dataset.state = running ? "run" : failed ? "fail" : "done";
    const omitted = c.kind === "omitted"; // No summary: one answer went without the older turns.
    c.label.textContent = tr(omitted
      ? running ? "内容太长，正在略过较早的几轮" : failed ? "内容太长，没能略过较早的几轮" : "这次回答略过了较早的几轮"
      : running ? "正在自动整理上下文" : failed ? "这次没有整理成功" : "已自动整理上下文");
    c.head.setAttribute("aria-expanded", String(!!c.open));
    c.body.hidden = !c.open;
    const rows = [];
    if (c.turns) rows.push([omitted ? "略过了" : "整理了", tr("较早的 {n} 轮", { n: c.turns })]);
    if (c.before) rows.push(["占用", percent(c.before) + (c.after && !running ? " → " + percent(c.after) : "")]);
    rows.push(["结果", tr(running ? "还没有结果"
      : omitted ? failed ? "对话还在。可以开始新对话，或者减少附件。" : "只有这次回答没看它们，也没有写摘要。原文没有删，往上翻还能看到。"
      : failed ? "对话不受影响，之后会再试。" : "较早的内容变成了摘要。原文没有删，往上翻还能看到。")]);
    if (!running && c.ms >= 100) rows.push(["用时", secondsText(c.ms)]);
    c.body.replaceChildren(el("dl", {}, rows.map(([name, value]) => el("div", {}, el("dt", { text: tr(name) }), el("dd", { text: value })))));
    return c.node;
  }
}
// Two leaves turn over while summarizing; then the book lies open.
function flipBook() {
  const svg = icon("book");
  svg.classList.add("flip");
  for (let i = 0; i < 2; i++) {
    const leaf = document.createElementNS(svg.namespaceURI, "path");
    leaf.setAttribute("class", "leaf");
    leaf.setAttribute("d", "M12 6q4-3 9-1v13q-5-2-9 1");
    svg.append(leaf);
  }
  return svg;
}