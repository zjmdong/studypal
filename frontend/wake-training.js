"use strict";
function validWakeProfiles(stored) {
  return Array.isArray(stored) ? stored.filter((p) =>
    typeof p?.phrase === "string" && typeof p.microphone === "string" &&
    Number.isInteger(p.level) && p.level >= 0 && p.level < 3) : [];
}
const wakeGuides = [
  "用平常的声音说「{phrase}」。",
  "像做题时一样，低头说「{phrase}」。",
  "稍微轻声一些，再说一次「{phrase}」。",
  "连起来说「{phrase}」，然后问一个简短的问题。",
  "最后验证一次，像平时一样说「{phrase}」。",
];
class WakeTraining {
  constructor(panel) {
    this.panel = panel;
    this.dialog = id("wake-dialog");
    this.select = id("train-phrase");
    this.serial = 0;
    this.select.onchange = () => this.render();
    id("open-wake-training").onclick = () => this.open();
    id("train-record").onclick = () => this.record();
    id("train-close").onclick = () => this.dialog.close();
    id("train-forget").onclick = () => {
      const phrase = this.select.value.toLowerCase();
      panel.wakeProfiles = panel.wakeProfiles.filter((p) => p.phrase.toLowerCase() !== phrase);
      id("wake-training-note").textContent = tr("校准已清除，保存设置后生效。");
      this.dialog.close();
    };
    this.dialog.addEventListener("close", () => this.finish());
    panel.dialog.addEventListener("close", () => {
      if (this.dialog.open) this.dialog.close();
    });
  }
  summary() {
    const phrases = [...new Set((this.panel.wakeProfiles || []).map((p) => p.phrase))];
    id("wake-training-note").textContent = phrases.length ?
      tr("已校准的唤醒词：{phrases}", {phrases: phrases.join(" · ")}) : "";
  }
  async open() {
    if (this.active) return;
    const panel = this.panel, values = panel.values();
    const {zh, en, customWake: custom, microphone} = values;
    const options = [zh, en, custom].filter((s, i, all) =>
      s && all.findIndex((p) => p.toLowerCase() === s.toLowerCase()) === i);
    const selected = custom || (uiLanguage === "en" ? en : zh);
    const run = this.active = { words: {zh, en, custom}, microphone, previous: [], busy: true };
    id("open-wake-training").disabled = true;
    panel.preview.stop();
    panel.request++;
    id("train-mic").textContent = microphone || tr("系统默认麦克风");
    panel.fillOptions(this.select, options.map((v) => [v, v]), options.find((v) => v.toLowerCase() === selected.toLowerCase()) || options[0] || "");
    this.render("准备中…");
    this.dialog.show();
    run.ready = (async () => {
      await invoke("validate_wake_words", run.words);
      if (run.closing) return;
      run.resume = await pauseForWakeTraining();
    })();
    try {
      await run.ready;
      run.busy = false;
      if (!run.closing) this.render();
    } catch (error) {
      if (!run.closing) this.render(String(error));
    }
  }
  async finish() {
    const run = this.active;
    if (!run || run.closing) return;
    run.closing = true;
    // Material keeps the native modal open throughout its exit animation.
    const closed = new Promise((resolve) => this.dialog.addEventListener("closed", resolve, {once: true}));
    if (run.pending) {
      await invoke("cancel_wake_sample", {id: run.id}).catch(() => {});
      await run.pending.catch(() => {});
    }
    await Promise.all([closed, run.ready?.catch(() => {})]);
    run.resume?.();
    this.active = null;
    id("open-wake-training").disabled = false;
  }
  render(message = "") {
    const run = this.active;
    if (!run || run.closing) return;
    const phrase = this.select.value, n = run.previous.length;
    id("train-step").textContent = tr("第 {n} / 5 次", {n: Math.min(5, n + 1)});
    id("train-progress").value = n;
    id("train-guide").textContent = run.done ? tr("五次录入已完成。") : tr(wakeGuides[n], {phrase});
    this.select.disabled = run.busy || n > 0;
    id("train-forget").hidden = run.busy || n > 0 || !this.panel.wakeProfiles.some((p) => p.phrase.toLowerCase() === phrase.toLowerCase());
    id("train-record").hidden = !!run.done;
    id("train-record").disabled = run.busy;
    id("train-close").textContent = tr(run.done ? "完成" : "取消");
    id("train-status").textContent = message ? uiError(message) : tr("点击录入，看到「请说」后开口。");
  }
  async record() {
    const run = this.active;
    if (!run || run.busy || run.closing || run.done) return;
    run.busy = true;
    const idForSample = run.id = ++this.serial;
    this.render("正在测量环境音，请稍候…");
    const events = new Channel();
    events.onmessage = (phase) => {
      if (run === this.active && run.id === idForSample && run.busy && !run.closing)
        this.render(phase === "listen" ? "请说，正在录音…" : "正在本机验证发音…");
    };
    const request = {...run.words, phrase: this.select.value, microphone: run.microphone,
      profiles: this.panel.wakeProfiles, previous: run.previous};
    run.pending = invoke("record_wake_sample", {id:run.id, request, events});
    let message;
    try {
      const result = await run.pending;
      if (run.closing) return;
      run.previous.push(result.trial);
      id("train-mic").textContent = result.trial.microphone;
      message = "已录入，可以继续。";
      if (result.verified) {
        const p = result.verified;
        this.panel.wakeProfiles = this.panel.wakeProfiles.filter((old) =>
          old.phrase.toLowerCase() !== p.phrase.toLowerCase() || old.microphone !== p.microphone);
        this.panel.wakeProfiles.push(p);
        run.done = true;
        message = "验证通过，保存设置后生效。";
        id("wake-training-note").textContent = tr("「{phrase}」已校准，保存设置后生效。", {phrase:p.phrase});
      }
    } catch (error) {
      message = String(error);
      if (["样本差异过大，请重新开始训练。", "麦克风已改变，请重新开始训练。"].includes(message))
        run.previous = [];
    } finally {
      run.pending = null;
      run.busy = false;
      if (!run.closing) this.render(message);
    }
  }
}
