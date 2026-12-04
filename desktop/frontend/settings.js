"use strict";
const id = (value) => document.getElementById(value);
const { invoke, Channel } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const official = "https://api.deepseek.com";
const apiTypes = ["chat", "asr", "tts"];
const defaultPrefs = {
  zh: localStorage.getItem("zh") || "小派",
  en: localStorage.getItem("en") || "Hey Pal",
  theme: "system",
  motion: "system",
  camera: "",
  microphone: "",
  nickname: "本地用户",
  persona: "启发式老师",
  tone: "耐心温和",
  systemPrompt: "关注学生指的那一步，每次给一个提示。",
  preferences: "",
  voice: "",
  emotion: "自然",
  rate: 1,
  volume: 80,
  speak: false,
};
function loadLocal(key, fallback) {
  try {
    return (
      JSON.parse(localStorage.getItem("studypal.desktop." + key)) ?? fallback
    );
  } catch {
    return fallback;
  }
}
function storeLocal(key, value) {
  try {
    localStorage.setItem("studypal.desktop." + key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}
function readPrefs() {
  const stored = loadLocal("prefs", {}),
    prefs = { ...defaultPrefs };
  for (const key of Object.keys(prefs))
    if (typeof stored?.[key] === typeof prefs[key]) prefs[key] = stored[key];
  prefs.rate = Math.max(0.6, Math.min(1.6, prefs.rate));
  prefs.volume = Math.max(0, Math.min(100, prefs.volume));
  prefs.apis = {};
  for (const type of apiTypes) {
    const item = stored?.apis?.[type];
    prefs.apis[type] = {
      url: item?.url || official,
      model: item?.model || (type === "chat" ? "deepseek-flash" : ""),
    };
  }
  return prefs;
}
function cloudOptions(prefs, keys = {}) {
  const { persona, tone, systemPrompt, preferences, voice } = prefs;
  const apis = Object.fromEntries(
    apiTypes.map((type) => [
      type,
      { ...prefs.apis[type], key: keys[type] || "" },
    ]),
  );
  return { persona, tone, systemPrompt, preferences, voice, apis };
}
function isOfficial(value) {
  try {
    return new URL(value || official).origin === official;
  } catch {
    return false;
  }
}
class PreferencesPanel {
  constructor(current, onSave) {
    this.current = current;
    this.onSave = onSave;
    this.dialog = id("settings");
    this.form = id("prefs-form");
    this.preview = new SpeechPlayer();
    this.request = 0;
    this.keys = {};
    this.section = "general";
    this.deviceRun = 0;
    this.controls = Object.fromEntries(
      Object.keys(defaultPrefs).map((k) => [
        k,
        this.form.elements.namedItem(k),
      ]),
    );
    document
      .querySelectorAll("[data-tab]")
      .forEach((b) => (b.onclick = () => this.tab(b.dataset.tab)));
    for (const k of ["rate", "volume"])
      this.controls[k].oninput = () => this.rangeLabels();
    id("api-service").onchange = () => {
      this.captureApi();
      this.api = id("api-service").value;
      this.showApi();
    };
    id("reveal-key").onclick = () =>
      this.showKey(id("api-key").type === "password");
    id("check-api").onclick = () => this.testService();
    id("api-url").oninput = () => {
      id("api-key").value = "";
      this.draftKeys[this.api] = "";
      this.modelMode();
    };
    id("refresh-devices").onclick = () => this.populateDevices();
    id("listen-voice").onclick = () => this.previewVoice();
    id("save-settings").onclick = () => this.save();
    id("cancel-settings").onclick = id("close-settings").onclick = () =>
      this.dialog.close();
    this.dialog.addEventListener("close", () => {
      this.deviceRun++;
      this.draftKeys = {};
      id("api-key").value = "";
      this.request++;
      this.preview.stop();
    });
    this.dialog.onclick = (e) => {
      if (e.target === this.dialog) {
        const r = this.dialog.getBoundingClientRect();
        if (
          e.clientX < r.left ||
          e.clientX > r.right ||
          e.clientY < r.top ||
          e.clientY > r.bottom
        )
          this.dialog.close();
      }
    };
    this.form.onsubmit = (e) => {
      e.preventDefault();
      this.save();
    };
  }
  open(tab = "general", profile = false) {
    if (this.dialog.open) {
      this.tab(tab);
      return;
    }
    this.draftApis = Object.fromEntries(
      apiTypes.map((t) => [t, { ...this.current.apis[t] }]),
    );
    this.draftKeys = { ...this.keys };
    this.api = "chat";
    id("api-service").value = this.api;
    for (const [key, ctrl] of Object.entries(this.controls)) {
      if (key === "speak") ctrl.checked = this.current.speak;
      else if (!["camera", "microphone"].includes(key))
        ctrl.value = this.current[key];
    }
    this.rangeLabels();
    this.showApi();
    this.tab(tab);
    id("voice-feedback").textContent = "";
    id("save-note").textContent = "";
    this.dialog.showModal();
    this.populateDevices(true);
    if (profile) this.controls.nickname.focus();
    else document.querySelector('[data-tab="' + tab + '"]').focus();
  }
  tab(tab) {
    this.section = tab;
    document
      .querySelectorAll("[data-tab]")
      .forEach((b) =>
        b.setAttribute("aria-current", String(b.dataset.tab === tab)),
      );
    document
      .querySelectorAll("[data-page]")
      .forEach((p) => (p.hidden = p.dataset.page !== tab));
    this.form.scrollTop = 0;
  }
  fillOptions(select, options, selected, defaultLabel) {
    select.replaceChildren(new Option(defaultLabel, ""));
    for (const [value, label] of options)
      if (value) select.add(new Option(label, value));
    if (selected && ![...select.options].some((o) => o.value === selected))
      select.add(new Option(selected + "（已选）", selected));
    select.value = selected || "";
  }
  async testService() {
    this.captureApi();
    const type = this.api,
      tag = ++this.request,
      feedback = id("api-feedback"),
      msg = this.problem(type, true);
    if (msg) {
      feedback.textContent = msg;
      return;
    }
    feedback.textContent = "正在连接…";
    try {
      await invoke("check_service", {
        options: cloudOptions(this.values(), this.draftKeys),
        service: type,
      });
      if (tag === this.request && type === this.api)
        feedback.textContent = "服务已响应，连接成功。";
    } catch (err) {
      if (tag === this.request && type === this.api)
        feedback.textContent = String(err);
    }
  }
  async previewVoice() {
    this.captureApi();
    const tag = ++this.request,
      feedback = id("voice-feedback");
    this.preview.stop();
    feedback.textContent = "正在合成试听…";
    try {
      await this.preview.unlock();
      const prefs = this.values();
      const pcm = await invoke("preview_voice", {
        options: cloudOptions(prefs, this.draftKeys),
      });
      if (tag !== this.request) return;
      feedback.textContent = "正在试听";
      this.preview.play(pcm, prefs);
      this.preview.finished(() => {
        feedback.textContent = "试听结束";
      });
    } catch (err) {
      if (tag === this.request) feedback.textContent = String(err);
    }
  }
  modelMode() {
    const native = this.api !== "chat" && isOfficial(id("api-url").value);
    id("api-model").disabled = native;
    id("api-model").placeholder = native
      ? "由 DeepSeek 语音服务提供"
      : "服务的模型标识";
  }
  async populateDevices(initial = false) {
    const run = ++this.deviceRun;
    const selected = {};
    id("devices-note").textContent = "正在读取本机设备…";
    id("refresh-devices").disabled = true;
    for (const kind of ["camera", "microphone"]) {
      this.controls[kind].disabled = true;
      selected[kind] = initial ? this.current[kind] : this.controls[kind].value;
      if (initial)
        this.fillOptions(
          this.controls[kind],
          [],
          selected[kind],
          kind === "camera" ? "系统默认摄像头" : "系统默认麦克风",
        );
    }
    try {
      const list = await invoke("list_devices");
      if (run !== this.deviceRun || !this.dialog.open) return;
      for (const [kind, label] of [
        ["camera", "摄像头"],
        ["microphone", "麦克风"],
      ]) {
        this.fillOptions(
          this.controls[kind],
          list[kind].map((name) => [name, name]),
          selected[kind],
          "系统默认" + label,
        );
      }
      id("devices-note").textContent = "已刷新本机可用设备。";
    } catch {
      if (run === this.deviceRun)
        id("devices-note").textContent = "未能列出设备，可以刷新重试。";
    } finally {
      if (run === this.deviceRun) {
        this.controls.camera.disabled = false;
        this.controls.microphone.disabled = false;
        id("refresh-devices").disabled = false;
      }
    }
  }
  showKey(on) {
    id("api-key").type = on ? "text" : "password";
    id("reveal-key").setAttribute("aria-label", on ? "隐藏密钥" : "显示密钥");
    id("reveal-key").setAttribute("aria-pressed", String(on));
  }
  showApi() {
    const api = this.draftApis[this.api];
    id("api-url").value = api.url;
    id("api-model").value = api.model;
    id("api-key").value = this.draftKeys[this.api] || "";
    this.modelMode();
    this.showKey(false);
    id("api-feedback").textContent = "";
  }
  captureApi() {
    this.draftApis[this.api] = {
      url: id("api-url").value.trim(),
      model: id("api-model").value.trim(),
    };
    this.draftKeys[this.api] = id("api-key").value.trim();
  }
  problem(type, required) {
    const { url, model } = this.draftApis[type];
    if (!url && !model && !this.draftKeys[type] && !required) return "";
    try {
      const endpoint = new URL(url),
        local = ["localhost", "127.0.0.1", "[::1]"].includes(endpoint.hostname);
      if (
        endpoint.protocol !== "https:" &&
        !(local && endpoint.protocol === "http:")
      )
        throw Error();
      if (
        endpoint.username ||
        endpoint.password ||
        endpoint.search ||
        endpoint.hash
      )
        throw Error();
    } catch {
      return "请输入有效的 HTTPS Base URL。本机服务也可使用 HTTP。";
    }
    if (!model && (!isOfficial(url) || type === "chat"))
      return "请填写模型名称。";
    return "";
  }
  rangeLabels() {
    id("rate-value").textContent =
      Number(this.controls.rate.value).toFixed(1) + "×";
    id("volume-value").textContent = this.controls.volume.value + "%";
  }
  values() {
    const values = {};
    for (const [key, ctrl] of Object.entries(this.controls))
      values[key] =
        ctrl.type === "checkbox"
          ? ctrl.checked
          : ctrl.type === "range"
            ? Number(ctrl.value)
            : ctrl.value.trim();
    values.nickname ||= "本地用户";
    return { ...values, apis: this.draftApis };
  }
  save() {
    this.captureApi();
    if (
      !/^[\u4e00-\u9fff]{1,12}$/u.test(this.controls.zh.value.trim()) ||
      !/^[A-Za-z]+(?: [A-Za-z]+){0,4}$/.test(this.controls.en.value.trim())
    ) {
      this.tab("voice");
      id("save-note").textContent =
        "中文唤醒词用 1–12 个汉字，英文用 1–5 个单词。";
      return;
    }
    for (const type of apiTypes) {
      const problem = this.problem(type, false);
      if (problem) {
        this.tab("api");
        this.api = type;
        id("api-service").value = type;
        this.showApi();
        id("api-feedback").textContent = problem;
        id("api-url").focus();
        return;
      }
    }
    const previous = this.current;
    this.current = this.values();
    this.keys = { ...this.draftKeys };
    const saved = storeLocal("prefs", this.current);
    this.dialog.close();
    this.onSave(this.current, previous, saved);
  }
}
