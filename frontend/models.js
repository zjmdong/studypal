"use strict";
// Model and thinking level of the open chat: one button, a slider panel, and a model list.
const effortLevels = ["none", "low", "high", "max"];
const effortText = {
  none: ["", "直接回答，最快"],
  low: ["低", "先想一小会儿再回答"],
  high: ["高", "想得更仔细，适合难题"],
  max: ["最高", "想得最久，留给特别难的题"],
};
class ModelPicker {
  constructor() {
    this.models = [];
    this.saved = { model: "", effort: "none" };
    this.request = 0;
    this.button = id("model-pick");
    this.panel = id("picker");
    this.list = id("model-list");
    this.note = id("slow-note");
    this.build();
    popOn(this.button, this.panel, () => {
      this.paintPanel();
      showPop(this.panel, this.button);
    });
    this.list.addEventListener("toggle", (e) =>
      this.name.setAttribute("aria-expanded", String(e.newState === "open")));
    this.list.addEventListener("keydown", (e) => this.moveInList(e));
    // The backend decides when a live session is slowed down, and whether to say so.
    listen("thinking_warning", ({ payload }) => this.slowed(payload.conversation_id));
    addEventListener("studypal-language", () => this.paint());
  }
  get model() {
    return this.models.find((m) => m.id === this.saved.model) || this.models[0];
  }
  get adjustable() {
    return !!this.model?.thinking.length;
  }
  get effort() {
    return this.model?.thinking.includes(this.saved.effort) ? this.saved.effort : "none";
  }
  // The levels on the slider. Some models offer fewer than others.
  get levels() {
    return this.adjustable ? this.model.thinking : effortLevels;
  }
  get thinking() {
    return this.effort !== "none";
  }
  label(model) {
    if (!model.name.startsWith("deepseek-")) return model.name;
    return ["DeepSeek", ...model.name.split("-").slice(1).map((w) => w.charAt(0).toUpperCase() + w.slice(1))].join(" ");
  }
  levelName(level) {
    return level === "none" ? tr(this.model?.always ? "思考最少" : "思考关闭") : tr("思考强度 {level}", { level: tr(effortText[level][0]) });
  }
  // Read the models of the configured service and this chat's choice.
  async load() {
    const tag = ++this.request, chat = current.id, { url, model } = prefs.apis.chat;
    try {
      const [models, saved] = await Promise.all([
        invoke("chat_models", { url, model }),
        historyWork(() => invoke("conversation_settings", { id: chat })),
      ]);
      if (tag !== this.request || chat !== current.id) return;
      this.models = models;
      this.saved = saved;
    } catch {
      if (tag !== this.request) return;
      this.models = [];
    }
    this.paint();
  }
  // Queued with the other database work, so the next question already uses it.
  async save(next) {
    const previous = this.saved, chat = current.id;
    this.saved = { ...previous, ...next };
    this.paint();
    try {
      await historyWork(() => invoke("set_conversation_settings", { id: chat, settings: { ...this.saved } }));
    } catch (err) {
      if (chat !== current.id) return;
      this.saved = previous;
      this.paint();
      toast(String(err));
    }
  }
  setModel(model) {
    // The configured model is saved as empty, so it follows later changes in Settings.
    const next = { model: model === this.models[0] ? "" : model.id };
    if (!model.thinking.includes(this.effort)) next.effort = "none";
    return this.save(next);
  }
  // The chat may name a model that the service configured now does not have.
  async settle() {
    if (this.saved.model && this.models.length && !this.models.some((m) => m.id === this.saved.model))
      await this.save({ model: "", effort: this.effort });
  }

  build() {
    this.level = el("b", { id: "picker-level" });
    this.hint = el("p", { class: "soft", id: "picker-note" });
    this.reset = iconButton("restore", "", () => {
      this.save({ effort: "none" });
      this.range.focus();
    });
    this.reset.classList.add("picker-reset");
    this.name = el("button", { type: "button", id: "picker-model", "aria-haspopup": "menu", "aria-expanded": "false", onclick: () => this.toggleList() });
    this.range = el("input", { type: "range", min: "0", max: "3", step: "1", id: "effort-range", autofocus: "" });
    // Dragging only repaints; the choice is saved once the slider is released.
    this.range.oninput = () => this.paintPanel(this.levels[+this.range.value]);
    this.range.onchange = () => this.save({ effort: this.levels[+this.range.value] });
    const sparks = [[9, 30], [19, 66], [27, 44], [38, 22], [47, 70], [58, 40], [67, 62], [78, 28], [88, 55]];
    this.slide = el("div", { class: "slide" },
      el("span", { class: "slide-fill" }, sparks.map(([x, y], i) => el("i", { style: `left:${x}%;top:${y}%;animation-delay:${-i * 0.43}s` }))),
      el("span", { class: "slide-thumb" }), this.range);
    this.panel.prepend(el("header", {}, this.level, this.reset), this.name, this.slide, this.hint);
  }
  paint() {
    this.button.hidden = !this.model;
    if (!this.model) return;
    const name = this.label(this.model), level = this.levelName(this.effort);
    const [brand, rest] = name.startsWith("DeepSeek ") ? ["DeepSeek ", name.slice(9)] : ["", name];
    this.button.replaceChildren(
      el("span", { class: "pick-text" }, el("span", { class: "pick-brand", text: brand }), rest),
      this.adjustable ? el("span", { class: "pick-level", text: this.thinking ? tr(effortText[this.effort][0]) : level }) : "",
      icon("down"));
    this.button.title = this.adjustable ? tr("模型 {name}，{level}", { name, level }) : tr("模型 {name}", { name });
    this.button.setAttribute("aria-label", this.button.title);
    if (this.panel.matches(":popover-open")) this.paintPanel();
    if (!live || !this.thinking) this.note.hidden = true;
    else if (!this.note.hidden) this.warn();
  }
  paintPanel(level = this.effort) {
    const can = this.adjustable, levels = this.levels, at = levels.indexOf(level), last = levels.length - 1;
    if (this.range.max !== String(last) || !this.slide.querySelector("s")) {
      this.slide.querySelectorAll("s").forEach((dot) => dot.remove());
      this.slide.querySelector(".slide-thumb").before(...levels.map((_, i) => el("s", { style: `--at:${i / last}` })));
      this.range.max = String(last);
    }
    this.panel.setAttribute("aria-label", tr("模型和思考强度"));
    this.panel.classList.toggle("locked", !can);
    this.slide.dataset.level = level;
    this.slide.style.setProperty("--p", at / last);
    this.level.textContent = can ? this.levelName(level) : tr("不能调节思考");
    const least = can && level === "none" && this.model.always;
    this.hint.textContent = tr(least ? "这个模型总会先想一下，这里让它想得最少"
      : can ? effortText[level][1] : "这个模型会按它自己的方式回答");
    this.range.disabled = !can;
    this.range.value = at;
    this.range.setAttribute("aria-label", tr("思考强度"));
    this.range.setAttribute("aria-valuetext", this.level.textContent);
    this.reset.hidden = !can || level === "none";
    this.reset.title = tr(this.model.always ? "恢复默认：最少" : "恢复默认：关闭");
    this.reset.setAttribute("aria-label", this.reset.title);
    this.name.replaceChildren(this.label(this.model), icon("chevron"));
  }
  open() {
    if (!this.model) return;
    this.paintPanel();
    if (!this.panel.matches(":popover-open")) showPop(this.panel, this.button);
  }
  toggleList() {
    if (this.list.matches(":popover-open")) return this.list.hidePopover();
    this.list.setAttribute("aria-label", tr("选择模型"));
    const row = (props, label, note, glyph) =>
      el("button", { type: "button", class: "list-row", ...props },
        el("span", {}, el("b", { text: label }), note && el("small", { text: note })), glyph && icon(glyph));
    this.list.replaceChildren(
      ...this.models.map((m) => {
        const on = m === this.model, blind = live && !m.image;
        const note = blind ? tr("看不了图，实时学习时不能用")
          : [tr(m.image ? "能看图" : "只能看文字"), tr(m.thinking.length ? "能调节思考" : "不能调节思考")].join(" · ");
        return row({
          role: "menuitemradio", "aria-checked": String(on), disabled: blind,
          onclick: () => {
            this.list.hidePopover();
            this.setModel(m);
            this.name.focus();
          },
        }, this.label(m), note, on && "check");
      }),
      el("hr"),
      row({
        role: "menuitem",
        onclick: () => {
          this.panel.hidePopover();
          settings.open("api");
        },
      }, tr("前往配置页")));
    this.list.showPopover();
    // Beside the panel: on the right if it fits, else on the left.
    const a = this.panel.getBoundingClientRect(), b = this.list.getBoundingClientRect(),
      top = this.name.getBoundingClientRect().top - 12;
    const right = a.right + 6 + b.width < innerWidth - 12;
    this.list.style.left = (right ? a.right + 6 : Math.max(12, a.left - 6 - b.width)) + "px";
    this.list.style.top = Math.max(12, Math.min(top, innerHeight - b.height - 12)) + "px";
    this.list.querySelector("[aria-checked=true]:not(:disabled), button:not(:disabled)")?.focus();
  }
  moveInList(e) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const rows = [...this.list.querySelectorAll("button:not(:disabled)")];
    rows[(rows.indexOf(document.activeElement) + step + rows.length) % rows.length].focus();
  }

  slowed(chat) {
    if (live && chat === current.id && this.thinking) this.warn();
  }
  // Shown above the input during a live session, where it covers neither page nor controls.
  warn() {
    const never = el("input", { type: "checkbox", id: "slow-never" });
    never.checked = !!id("slow-never")?.checked && !this.note.hidden;
    const leave = () => {
      if (never.checked) invoke("mute_thinking_warning", { muted: true }).catch((err) => toast(String(err)));
      this.note.hidden = true;
    };
    this.note.replaceChildren(
      icon("time"),
      el("p", { text: tr("开启思考后，实时学习的回答会明显变慢。") }),
      el("div", { class: "note-actions" },
        el("label", {}, never, tr("不再提示")),
        textButton("text", tr("继续使用"), leave),
        textButton("filled-tonal", tr("关闭思考"), () => {
          leave();
          this.save({ effort: "none" });
        })));
    this.note.hidden = false;
  }
}
