"use strict";
function validWakeProfiles(stored) {
  return Array.isArray(stored) ? stored.filter((p) =>
    typeof p?.phrase === "string" && typeof p.microphone === "string" &&
    Number.isInteger(p.level) && p.level >= 0 && p.level < 3) : [];
}
const wakeGuides = [
  "请说出这个词",
  "低头看着桌面，再说一次",
  "这次轻声一点",
  "说完唤醒词，接着问一个简短的问题",
  "最后一次，像平时一样说",
];
class WakeTraining {
  constructor(panel) {
    this.panel = panel;
    this.dialog = id("wake-dialog");
    this.select = id("train-phrase");
    this.serial = 0;
    this.select.onchange = () => this.startWord();
    id("open-wake-training").onclick = () => this.retrain();
    id("train-back").onclick = () => this.dialog.close();
    this.dialog.addEventListener("close", () => this.finish());
    // A custom wake word replaces the default ones, which stay visible for reference.
    panel.controls.customWake.addEventListener("input", () => this.summary());
  }

  // The phrases StudyPal listens for with the words in the form.
  words() {
    const {zh, en, customWake: custom} = this.panel.values();
    return custom ? [custom] : [zh, en].filter((s) => s);
  }

  trained() {
    const words = this.words().map((w) => w.toLowerCase());
    return [...new Set((this.panel.wakeProfiles || []).map((p) => p.phrase))]
      .filter((phrase) => words.includes(phrase.toLowerCase()));
  }

  summary() {
    const custom = !!this.panel.controls.customWake.value.trim();
    for (const field of document.querySelectorAll(".fixed-wake"))
      field.classList.toggle("inactive", custom);
    const phrases = this.trained();
    id("open-wake-training").textContent = tr(phrases.length ? "重新训练唤醒词" : "开始训练");
    id("wake-training-note").textContent = phrases.length
      ? tr("已训练的唤醒词：{phrases}", {phrases: phrases.join(uiLanguage === "en" ? ", " : "，")}) : "";
  }

  async retrain() {
    if (this.active) return;
    if ((this.panel.wakeProfiles || []).length) {
      const yes = await askChoice("重新训练唤醒词？",
        "这会清除所有已训练的唤醒词数据，恢复默认状态，然后重新开始训练。", "重新训练", "取消");
      if (!yes) return;
      this.panel.wakeProfiles = [];
      this.summary();
      id("wake-training-note").textContent = tr("训练数据已清除，保存设置后生效。");
    }
    this.open();
  }

  open() {
    if (this.active) return;
    const panel = this.panel;
    const {zh, en, customWake: custom, microphone} = panel.values();
    const words = this.words();
    const preferred = custom || (uiLanguage === "en" ? en : zh);
    const selected = words.find((w) => w.toLowerCase() === preferred.toLowerCase()) || words[0] || "";
    const run = this.active = {words: {zh, en, custom}, microphone, revision: 0};
    panel.fillOptions(this.select, words.map((word) => [word, word]), selected);
    this.select.disabled = false;
    id("open-wake-training").disabled = true;
    panel.preview.stop();
    panel.request++;
    run.ready = (async () => {
      // Close the native settings modal, leaving its form and drafts in place.
      await panel.dialog.close();
      const shown = this.dialog.show();
      run.resume = await pauseForWakeTraining();
      await shown;
    })();
    this.startWord();
  }

  render(step, phase, message = "") {
    const phrase = this.select.value;
    const guide = message ? uiError(message) : tr(
      phase === "prepare" ? "正在准备麦克风…" :
      phase === "check" ? "正在确认…" :
      phase === "done" ? "录入完成" : wakeGuides[step - 1]);
    id("train-guide").textContent = guide;
    id("train-word").textContent = phrase;
    const upcoming = id("train-upcoming");
    upcoming.replaceChildren(...Array.from({length: 5 - step}, () => {
      const line = document.createElement("span");
      line.textContent = phrase;
      return line;
    }));
    id("train-step").textContent = step + " / 5";
    id("train-step").setAttribute("aria-label", tr("第 {n} / 5 次", {n: step}));
  }

  stopWorker(run) {
    if (run.id) void invoke("cancel_wake_training", {id: run.id}).catch(() => {});
  }

  startWord() {
    const run = this.active;
    if (!run || run.closing) return;
    const revision = ++run.revision;
    const current = () => run.revision === revision && !run.closing;
    this.stopWorker(run);
    const phrase = this.select.value;
    this.render(1, "prepare");
    // A change can arrive during microphone startup, inference, or a previous
    // change. Wait for the previous worker to release the device before opening it.
    const previous = run.task;
    run.task = (async () => {
      try {
        await previous;
        await run.ready;
        if (!current()) return;
        const idForWord = run.id = ++this.serial;
        const events = new Channel();
        events.onmessage = (event) => {
          if (current()) this.render(event.step, event.phase, event.message);
          else if (event.phase === "prepare")
            void invoke("cancel_wake_training", {id: idForWord}).catch(() => {});
        };
        const profile = await invoke("train_wake_word", {id: idForWord, events, request: {
          ...run.words, phrase, microphone: run.microphone, profiles: this.panel.wakeProfiles,
        }});
        if (!current()) return;
        this.panel.wakeProfiles = this.panel.wakeProfiles.filter((p) =>
          p.phrase.toLowerCase() !== profile.phrase.toLowerCase() || p.microphone !== profile.microphone);
        this.panel.wakeProfiles.push(profile);
        this.summary();
        id("wake-training-note").textContent = tr("「{phrase}」已训练，保存设置后生效。", {phrase});
        this.select.disabled = true;
        this.render(5, "done");
        run.returnTimer = setTimeout(() => this.dialog.close(), 900);
      } catch (error) {
        if (current()) this.render(1, "error", String(error));
      } finally {
        run.id = null;
      }
    })();
  }

  async finish() {
    const run = this.active;
    if (!run || run.closing) return;
    run.closing = true;
    clearTimeout(run.returnTimer);
    const closed = new Promise((resolve) => this.dialog.addEventListener("closed", resolve, {once: true}));
    this.stopWorker(run);
    await Promise.all([closed, run.task]);
    run.resume?.();
    this.active = null;
    id("open-wake-training").disabled = false;
    await this.panel.dialog.show();
    if (this.panel.dialog.open) id("open-wake-training").focus();
  }
}
