"use strict";
const id = (value) => document.getElementById(value);
const { invoke, Channel } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const official = "https://api.deepseek.com";
const apiTypes = ["chat", "asr", "tts"];
const officialPaths = {
  chat: "/chat/completions",
  asr: "/v1/tools/asr",
  tts: "/v1/tools/tts",
};
// The chat provider follows from the address, so it is not stored.
const chatProviders = {
  deepseek: [official + officialPaths.chat, "deepseek-flash"],
  opencode: ["https://opencode.ai/inference/go", "deepseek-v4.1-flash"],
  compatible: ["http://127.0.0.1:8000/v1", ""],
};
function chatProvider(value) {
  if (isOfficial(value)) return "deepseek";
  try {
    const url = new URL(value);
    const known = url.origin === "https://opencode.ai" || ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname);
    if (known && /^\/(inference|zen)\/go(\/|$)/.test(url.pathname)) return "opencode";
  } catch {}
  return "compatible";
}
// Each service keeps its own provider. These are mainland endpoints.
const speechProviders = {
  deepseek: {
    asr: [official + officialPaths.asr, ""], tts: [official + officialPaths.tts, ""],
    voices: [["stella", "Stella · 海星（女声）"], ["tide", "Tide · 暗潮（男声）"]],
  },
  zhipu: {
    asr: ["https://open.bigmodel.cn/api/paas/v4", "glm-asr-2512"],
    tts: ["https://open.bigmodel.cn/api/paas/v4", "glm-tts"],
    voices: ["tongtong", "chuichui", "xiaochen", "jam", "kazi", "douji", "luodo"],
  },
  siliconflow: {
    asr: ["https://api.siliconflow.cn/v1", "FunAudioLLM/SenseVoiceSmall"],
    tts: ["https://api.siliconflow.cn/v1", "FunAudioLLM/CosyVoice2-0.5B"],
    voices: [],
  },
  bailian: {
    asr: ["https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen3-asr-flash"],
    tts: ["https://dashscope.aliyuncs.com/api/v1", "qwen3-tts-flash"],
    voices: ["Cherry", "Ethan", "Serena"],
  },
  doubao: {
    asr: ["https://openspeech.bytedance.com", "volc.bigasr.auc_turbo"],
    tts: ["https://voice.cn-beijing.volces.com", "doubao-seed-tts-3.0"],
    voices: ["multi_female_tuanzi_v3_uranus_bigtts"],
  },
  compatible: {
    asr: ["http://127.0.0.1:8000/v1", ""], tts: ["http://127.0.0.1:8000/v1", ""],
    voices: [],
  },
};
const legacyDefaults = {
  persona: {
    启发式老师:
      "先找出学生正在使用的概念，用一个引导问题帮助学生推导当前步骤。",
    同桌学伴: "以同桌的口吻一起检查草稿，用学生自己的记号讨论一步。",
    严谨教练: "先核对运算前提、定义域与符号，指出当前推导所依据的规则。",
  },
  tone: {
    耐心温和: "用温和短句，给学生留出思考的空间。",
    轻松活泼: "用自然、轻快的课堂口语，必要时给一个具体类比。",
    简洁直接: "开头直接说出要点，省去铺垫，用最短的表述说明理由。",
  },
};
const builtinTutorNames = () => (window.builtinTutors || []).map((t) => t.name);
// Where `prompt` starts with `old`, ignoring spaces and line endings, the index just
// after it; otherwise -1. Builds and edits may store different line breaks.
function afterPrefix(prompt, old) {
  const want = old.replace(/\s+/g, "");
  let matched = 0, i = 0;
  for (; i < prompt.length && matched < want.length; i++) {
    if (/\s/.test(prompt[i])) continue;
    if (prompt[i] !== want[matched]) return -1;
    matched++;
  }
  return matched === want.length ? i : -1;
}
// Settings saved before the built-in profiles. The old default prompt becomes the
// automatic one on every launch, so a copy written back later is still replaced.
// The five single-style profiles are added once, so deleting one sticks.
function upgradeConfigs(configs, stored) {
  for (const config of configs)
    for (const old of window.legacyTutorPrompts || []) {
      const end = afterPrefix(config.prompt, old);
      if (end < 0) continue;
      const rest = config.prompt.slice(end).trim();
      config.prompt = window.defaultTutorPrompt + (rest ? "\n" + rest : "");
      break;
    }
  if (stored.tutorProfiles >= 2) return configs;
  for (const tutor of window.builtinTutors || [])
    if (!configs.some((c) => c.name === tutor.name)) configs.push({ ...tutor });
  return configs;
}
function readConfigs(stored) {
  if (Array.isArray(stored.configs)) {
    const configs = stored.configs.filter(
      (c) =>
        c &&
        typeof c.name === "string" &&
        c.name.trim() &&
        typeof c.prompt === "string" &&
        c.prompt.trim(),
    );
    if (configs.length) return upgradeConfigs(configs, stored);
  }
  const defaults = (window.builtinTutors || []).map((t) => ({ ...t }));
  if (!defaults.length) defaults.push({ name: "小派老师", prompt: window.defaultTutorPrompt });
  if (
    !stored.persona &&
    !stored.tone &&
    !stored.systemPrompt &&
    !stored.profiles
  )
    return defaults;
  const personas = { ...legacyDefaults.persona, ...stored.profiles?.persona };
  const tones = { ...legacyDefaults.tone, ...stored.profiles?.tone };
  const activePersona = stored.persona || "启发式老师",
    activeTone = stored.tone || "耐心温和";
  function migrate(persona, tone) {
    const name = persona + " · " + tone;
    if (defaults.some((c) => c.name === name)) return;
    defaults.push({
      name,
      prompt: [
        window.defaultTutorPrompt,
        personas[persona],
        tones[tone],
        stored.systemPrompt,
      ]
        .filter(Boolean)
        .join("\n"),
    });
  }
  migrate(activePersona, activeTone);
  for (const [name, value] of Object.entries(personas))
    if (value !== legacyDefaults.persona[name]) migrate(name, activeTone);
  for (const [name, value] of Object.entries(tones))
    if (value !== legacyDefaults.tone[name]) migrate(activePersona, name);
  return defaults;
}
function askName(title, initial, max, apply) {
  const dialog = id("name-dialog"),
    field = id("name-value");
  id("name-label").textContent = tr(title);
  id("name-error").textContent = "";
  field.value = initial;
  field.maxLength = max;
  id("name-cancel").onclick = () => dialog.close();
  id("name-form").onsubmit = async (e) => {
    e.preventDefault();
    const value = field.value.trim();
    const error = value ? await apply(value) : "请输入名称。";
    if (error) {
      id("name-error").textContent = tr(error);
      field.focus();
      return;
    }
    dialog.close();
  };
  dialog.show().then(() => {
    if (dialog.open) {
      field.focus();
      field.select();
    }
  });
}
// Resolves true when the person picks the main action.
function askChoice(title, detail, ok, cancel, danger = false) {
  const dialog = id("ask-dialog");
  id("ask-label").textContent = tr(title);
  id("ask-detail").textContent = tr(detail);
  id("ask-ok").textContent = tr(ok);
  id("ask-ok").classList.toggle("danger", danger);
  id("ask-cancel").textContent = cancel ? tr(cancel) : "";
  id("ask-cancel").hidden = !cancel;
  return new Promise((resolve) => {
    let chosen = false;
    id("ask-cancel").onclick = () => dialog.close();
    id("ask-form").onsubmit = (e) => {
      e.preventDefault();
      chosen = true;
      dialog.close();
    };
    dialog.addEventListener("closed", () => resolve(chosen), { once: true });
    dialog.show();
  });
}
let deviceList, listingDevices;
function fetchDevices() {
  return (listingDevices ||= invoke("list_devices")
    .then((list) => (deviceList = list))
    .finally(() => (listingDevices = null)));
}
setTimeout(() => fetchDevices().catch(() => {}), 500);
const defaultPrefs = {
  zh: localStorage.getItem("zh") || "小派",
  en: localStorage.getItem("en") || "Hey Pal",
  customWake: "",
  language: "zh-CN",
  theme: "system",
  motion: "system",
  camera: "",
  viewMode: "page",
  viewTurn: "0",
  imageStyle: "original",
  autoExposure: true,
  microphone: "",
  nickname: "本地用户",
  configName: "小派老师",
  preferences: "",
  voice: "",
  emotion: "自然",
  rate: 1,
  volume: 80,
  speak: false,
  followUp: false,
  updateAutomatic: true,
  updateSource: "auto",
};
const switchPrefs = ["autoExposure", "speak", "followUp", "updateAutomatic"];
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
// The chosen size per camera, such as {"HD Webcam": "3840x2160"}. 1080p is not stored.
function validResolutions(stored) {
  return Object.fromEntries(Object.entries(stored && typeof stored === "object" ? stored : {})
    .filter(([, size]) => /^\d{3,5}x\d{3,5}$/.test(size)));
}
function readPrefs() {
  const stored = loadLocal("prefs", {}),
    prefs = { ...defaultPrefs };
  for (const key of Object.keys(prefs))
    if (typeof stored?.[key] === typeof prefs[key]) prefs[key] = stored[key];
  prefs.language = prefs.language === "en" ? "en" : "zh-CN";
  prefs.rate = Math.max(0.6, Math.min(1.6, prefs.rate));
  prefs.volume = Math.max(0, Math.min(100, prefs.volume));
  prefs.wakeProfiles = validWakeProfiles(stored.wakeProfiles);
  prefs.resolutions = validResolutions(stored.resolutions);
  prefs.apis = {};
  for (const type of apiTypes) {
    const item = stored?.apis?.[type];
    prefs.apis[type] = {
      url:
        !item?.url ||
        [official, official + "/", official + "/v1"].includes(item.url)
          ? official + officialPaths[type]
          : item.url,
      model: item?.model || (type === "chat" ? "deepseek-flash" : ""),
    };
    if (type !== "chat")
      prefs.apis[type].provider = Object.hasOwn(speechProviders, item?.provider)
        ? item.provider : isOfficial(prefs.apis[type].url) ? "deepseek" : "compatible";
  }
  prefs.configs = readConfigs(stored);
  prefs.tutorProfiles = 2;
  // Without a saved choice, keep a profile carried over from old settings, else the automatic one.
  if (
    !stored.configName ||
    !prefs.configs.some((c) => c.name === prefs.configName)
  )
    prefs.configName = (prefs.configs.find((c) => !builtinTutorNames().includes(c.name)) || prefs.configs[0]).name;
  return prefs;
}
function cloudOptions(prefs, keys = {}) {
  const { preferences, voice } = prefs;
  const systemPrompt =
    prefs.configs.find((c) => c.name === prefs.configName)?.prompt ||
    window.defaultTutorPrompt;
  const apis = Object.fromEntries(
    apiTypes.map((type) => [
      type,
      { ...prefs.apis[type], key: keys[type] || "" },
    ]),
  );
  return {
    systemPrompt,
    preferences,
    voice,
    apis,
  };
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
    const defaultEntrance = this.dialog.getOpenAnimation;
    this.dialog.getOpenAnimation = () => {
      const origin = this.openOrigin;
      this.openOrigin = null;
      if (!origin) return defaultEntrance();
      const rect = this.dialog.querySelector(".settings-shell").getBoundingClientRect();
      const dx = origin.x - (rect.left + rect.width / 2);
      const dy = origin.y - (rect.top + rect.height / 2);
      const start = Math.min(1, origin.size / Math.max(1, rect.width, rect.height));
      return {
        scrim: [[[{opacity: 0}, {opacity: 0.32}], {duration: 240}]],
        dialog: [[[
          {transform: `translate(${dx}px, ${dy}px) scale(${start})`, opacity: 0.35},
          {transform: "translate(0, 0) scale(1)", opacity: 1},
        ], {duration: 320, easing: "cubic-bezier(0.2, 0, 0, 1)"}]],
      };
    };
    this.form = id("prefs-form");
    this.preview = new SpeechPlayer();
    this.request = 0;
    this.keys = {};
    this.section = "general";
    this.keyVersion = this.promptVersion = 0;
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
    id("export-diagnostics").onclick = () => this.exportDiagnostics();
    for (const k of ["rate", "volume"])
      this.controls[k].oninput = () => this.rangeLabels();
    id("api-service").onchange = () => {
      this.captureApi();
      this.api = id("api-service").value;
      this.showApi();
    };
    id("chat-provider").onchange = () => {
      const [url, model] = chatProviders[id("chat-provider").value];
      this.draftApis.chat = { url, model };
      this.draftKeys.chat = "";
      this.editedKeys.delete("chat");
      this.request++;
      this.showApi();
    };
    // The text field keeps the model's id, whichever of the two controls is shown.
    id("go-model").onchange = () => (id("api-model").value = id("go-model").value);
    id("refresh-models").onclick = () => this.loadGoModels(true);
    id("speech-provider").onchange = () => {
      const provider = id("speech-provider").value;
      const [url, model] = speechProviders[provider][this.api];
      this.draftApis[this.api] = { provider, url, model };
      this.draftKeys[this.api] = "";
      this.editedKeys.delete(this.api);
      this.request++;
      this.preview.stop();
      if (this.api === "tts") this.fillVoices("");
      this.showApi();
    };
    id("reveal-key").onclick = () =>
      this.showKey(id("api-key").type === "password");
    // WebView2 adds its own reveal button inside the Material field's shadow root.
    const keyField = id("api-key");
    customElements.whenDefined(keyField.localName).then(async () => {
      await keyField.updateComplete;
      const style = new CSSStyleSheet();
      style.replaceSync("input::-ms-reveal { display: none; }");
      keyField.shadowRoot.adoptedStyleSheets = [...keyField.shadowRoot.adoptedStyleSheets, style];
    });
    id("check-api").onclick = () => this.testService();
    this.controls.language.onchange = () => {
      setLanguage(this.controls.language.value);
      this.fillVoices(this.voiceValue());
      this.training.summary();
      this.modelMode();
      const configOptions = this.controls.configName.options;
      for (const option of configOptions)
        if (builtinTutorNames().includes(option.value))
          option.displayText = option.querySelector("[slot=headline]").textContent = tr(option.value);
      for (const [kind, label] of [
        ["camera", "系统默认摄像头"],
        ["microphone", "系统默认麦克风"],
      ]) {
        const first = this.controls[kind].options[0];
        if (first && !first.value)
          first.displayText = first.querySelector("[slot=headline]").textContent = tr(label);
      }
      for (const select of Object.values(this.controls).filter(
        (ctrl) => ctrl.localName === "md-outlined-select",
      )) {
        const option = select.options.find((o) => o.value === select.value);
        if (option) select.displayText = option.textContent.trim();
      }
      id("reveal-key").setAttribute(
        "aria-label",
        tr(id("api-key").type === "password" ? "显示密钥" : "隐藏密钥"),
      );
      for (const key of [
        "api-feedback",
        "voice-feedback",
        "save-note",
      ])
        id(key).textContent = "";
    };
    this.controls.configName.onchange = () => this.showConfig();
    // macOS does not let apps set a USB camera's exposure.
    id("auto-exposure").hidden = isMac;
    this.controls.viewMode.addEventListener("change", () => this.showTurn());
    this.controls.camera.addEventListener("change", () => this.fillResolutions());
    id("camera-resolution").onchange = () => {
      const size = id("camera-resolution").value;
      if (size === "1920x1080") delete this.resolutions[this.controls.camera.value];
      else this.resolutions[this.controls.camera.value] = size;
    };
    this.controls.voice.onchange = () => {
      id("other-voice-field").hidden = this.controls.voice.value !== "custom";
    };
    id("add-config").onclick = () =>
      askName("新增辅导配置", "", 48, (name) => {
        if (this.configs.some((c) => c.name === name)) return "已有同名配置。";
        this.configs.push({ name, prompt: window.defaultTutorPrompt });
        this.fillConfigs(name);
        this.showConfig();
      });
    id("delete-config").onclick = async () => {
      const name = this.controls.configName.value;
      const shown = builtinTutorNames().includes(name) ? tr(name) : name;
      if (this.configs.length < 2 || !await askChoice(
        tr("删除「{name}」？", { name: shown }), "删除后无法恢复。保存设置后生效。", "删除", "取消")) return;
      this.configs = this.configs.filter((c) => c.name !== name);
      this.fillConfigs(this.configs[0].name);
      this.showConfig();
    };
    id("config-prompt").oninput = () => {
      this.configs.find(
        (c) => c.name === this.controls.configName.value,
      ).prompt = id("config-prompt").value;
      this.updatePrompt();
    };
    const disclosure = id("show-effective-prompt");
    disclosure.onclick = () => {
      const field = id("effective-prompt");
      field.hidden = !field.hidden;
      disclosure.setAttribute("aria-expanded", String(!field.hidden));
    };
    this.controls.preferences.oninput = () => this.updatePrompt();
    id("api-key").oninput = () => {
      this.inherited = false;
      this.editedKeys.add(this.api);
      this.keyVersion++;
    };
    id("api-url").oninput = () => {
      id("api-key").value = "";
      this.draftKeys[this.api] = "";
      this.editedKeys.delete(this.api);
      this.keyVersion++;
      this.inherited = false;
      if (this.draftApis[this.api].provider === "deepseek" && !isOfficial(id("api-url").value)) {
        this.draftApis[this.api].provider = id("speech-provider").value = "compatible";
        if (this.api === "tts") this.fillVoices(this.voiceValue());
      }
      this.showKey(false);
      this.modelMode();
    };
    this.training = new WakeTraining(this);
    id("listen-voice").onclick = () => this.previewVoice();
    id("save-settings").onclick = () => this.save();
    id("cancel-settings").onclick = id("close-settings").onclick = () =>
      this.dialog.close();
    this.dialog.addEventListener("close", () => {
      if (this.training.active) return; // The training view temporarily owns the modal.
      if (uiLanguage !== this.current.language)
        setLanguage(this.current.language);
      this.deviceRun++;
      this.keyVersion++;
      this.draftKeys = {};
      id("api-key").value = "";
      this.request++;
      this.preview.stop();
    });
    this.form.onsubmit = (e) => {
      e.preventDefault();
      this.save();
    };
  }
  open(tab = "general", origin = null) {
    if (this.training.active) return;
    if (this.dialog.open) {
      this.tab(tab);
      return;
    }
    this.draftApis = Object.fromEntries(
      apiTypes.map((t) => [t, { ...this.current.apis[t] }]),
    );
    this.wakeProfiles = [...this.current.wakeProfiles];
    this.resolutions = { ...this.current.resolutions };
    this.draftKeys = {};
    this.editedKeys = new Set();
    this.configs = this.current.configs.map((c) => ({ ...c }));
    this.fillConfigs(this.current.configName);
    this.api = "chat";
    id("api-service").value = this.api;
    for (const [key, ctrl] of Object.entries(this.controls)) {
      if (switchPrefs.includes(key)) ctrl.selected = this.current[key];
      else if (!["camera", "microphone", "configName"].includes(key))
        ctrl.value = this.current[key];
    }
    if (this.current.nickname === "本地用户") this.controls.nickname.value = "";
    // After the wake words are in the form, so a saved custom word counts as trained.
    this.training.summary();
    this.fillVoices(this.current.voice);
    this.showConfig();
    this.rangeLabels();
    this.showApi();
    this.tab(tab);
    id("voice-feedback").textContent = "";
    id("save-note").textContent = "";
    for (const entry of document.querySelectorAll("[data-tab]"))
      entry.toggleAttribute("autofocus", entry.dataset.tab === tab);
    this.openOrigin = origin;
    this.dialog.show();
    space.openPage();
    this.populateDevices(true);
    this.fillResolutions();
    this.showTurn();
  }
  showConfig() {
    id("config-prompt").value = this.configs.find(
      (c) => c.name === this.controls.configName.value,
    ).prompt;
    this.updatePrompt();
  }
  async updatePrompt() {
    const version = ++this.promptVersion;
    try {
      const text = await invoke("preview_instruction", {
        options: cloudOptions(this.values()),
      });
      if (version === this.promptVersion) id("effective-prompt").value = text;
    } catch {
      if (version === this.promptVersion)
        id("effective-prompt").value = tr("无法读取系统提示词");
    }
  }
  tab(tab) {
    this.section = tab;
    document.querySelectorAll("[data-tab]").forEach((b) => {
      const active = b.dataset.tab === tab;
      b.classList.toggle("selected", active);
      b.setAttribute("aria-current", String(active));
    });
    document
      .querySelectorAll("[data-page]")
      .forEach((p) => (p.hidden = p.dataset.page !== tab));
    this.form.scrollTop = 0;
  }
  fillConfigs(selected) {
    // At least one profile stays.
    id("delete-config").disabled = this.configs.length < 2;
    this.fillOptions(this.controls.configName,
      this.configs.map(({name}) => [name, builtinTutorNames().includes(name) ? tr(name) : name]), selected);
  }
  voiceValue() {
    return this.controls.voice.value === "custom" ? id("other-voice").value.trim() : this.controls.voice.value;
  }
  fillVoices(value) {
    const { provider, model } = this.draftApis.tts;
    const voices = provider === "siliconflow" && model === speechProviders.siliconflow.tts[1]
      ? ["alex", "anna", "bella", "benjamin"].map(name => [model + ":" + name, name])
      : speechProviders[provider].voices.map(v => Array.isArray(v) ? [v[0], tr(v[1])] : [v, v]);
    const custom = value && !voices.some(([key]) => key === value);
    this.fillOptions(this.controls.voice, [...voices, ["custom", tr("自定义音色…")]],
      custom ? "custom" : value, "服务默认");
    id("other-voice").value = custom ? value : "";
    this.controls.voice.onchange();
  }
  fillOptions(select, options, selected, defaultLabel) {
    const choices = new Map(defaultLabel ? [["", tr(defaultLabel)], ...options] : options);
    if (!choices.has(selected))
      choices.set(selected, tr("{name}（已选）", { name: selected }));
    const items = Array.from(choices, ([value, label]) => {
      const item = materialOption(label, value);
      // Material normally reads the slotted headline after its first render.
      // Supply it before inserting the options, including the empty default value.
      item.selected = value === selected;
      return item;
    });
    select.replaceChildren(...items);
    select.value = selected;
    select.displayText = choices.get(selected);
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
    feedback.textContent = tr("正在连接…");
    try {
      await invoke("check_service", {
        options: cloudOptions(this.values(), this.draftKeys),
        service: type,
      });
      if (tag === this.request && type === this.api)
        feedback.textContent = tr("服务已响应，连接成功。");
    } catch (err) {
      if (tag === this.request && type === this.api)
        feedback.textContent = uiError(err);
    }
  }
  async previewVoice() {
    this.captureApi();
    const tag = ++this.request,
      feedback = id("voice-feedback");
    this.preview.stop();
    feedback.textContent = tr("正在合成试听…");
    try {
      await this.preview.unlock();
      const prefs = this.values();
      const pcm = await invoke("preview_voice", {
        language: uiLanguage,
        options: cloudOptions(prefs, this.draftKeys),
      });
      if (tag !== this.request) return;
      feedback.textContent = tr("正在试听");
      this.preview.play(pcm, prefs);
      this.preview.finished(() => {
        feedback.textContent = tr("试听结束");
      });
    } catch (err) {
      if (tag === this.request) feedback.textContent = uiError(err);
    }
  }
  // OpenCode Go publishes its models, so they are chosen from a list.
  async loadGoModels(force = false) {
    const run = (this.goRun = (this.goRun || 0) + 1), select = id("go-model"), note = id("go-model-note");
    const fill = () => {
      const model = (id("api-model").value ||= chatProviders.opencode[1]);
      this.fillOptions(select, (this.goModels || []).map((m) =>
        [m.id, m.image ? m.name : m.name + " · " + tr("只能看文字")]), model);
    };
    fill();
    select.setAttribute("aria-busy", "true");
    note.textContent = tr("正在获取模型列表…");
    const found = await invoke("opencode_models", { url: id("api-url").value.trim(), force }).catch(() => null);
    if (run !== this.goRun) return;
    select.removeAttribute("aria-busy");
    if (found) this.goModels = found.models;
    // A model left over from another provider is not in the list.
    if (found?.live && !found.models.some((m) => m.id === id("api-model").value)) id("api-model").value = "";
    fill();
    note.textContent = found?.live ? tr("已获取 {n} 个可用模型。", { n: found.models.length })
      : tr("暂时获取不到最新列表，可以先用这里列出的模型。");
  }
  modelMode() {
    const chat = this.api === "chat" && chatProvider(id("api-url").value.trim()), go = chat === "opencode";
    id("go-model-field").hidden = !go;
    id("api-model-field").hidden = go;
    if (chat) id("chat-provider").value = chat;
    if (go) this.loadGoModels();
    else this.goRun = (this.goRun || 0) + 1;
    const provider = this.draftApis[this.api].provider;
    const native = provider === "deepseek";
    const label = tr(this.api === "asr" && provider === "doubao" ? "资源 ID" : "模型名称");
    id("api-model-label").textContent = label;
    id("api-model").setAttribute("aria-label", label);
    id("api-model").disabled = native;
    if (native)
      id("api-model").value =
        "DeepSeek " + this.api.toUpperCase() + tr("（服务内置）");
    else if (id("api-model").value.endsWith(tr("（服务内置）")))
      id("api-model").value = "";
    id("api-model").placeholder = native
      ? tr("由 DeepSeek 语音服务提供")
      : tr("服务的模型标识");
  }
  // Detected pages turn upright by themselves. The whole picture needs a fixed rotation.
  showTurn() {
    id("view-turn").hidden = this.controls.viewMode.value !== "whole";
  }
  async fillResolutions() {
    const run = (this.modeRun = (this.modeRun || 0) + 1),
      select = id("camera-resolution"),
      camera = this.controls.camera.value,
      saved = this.resolutions[camera] || "1920x1080";
    const label = (size, fps) => size.replace("x", " × ") + (fps ? " · " + Math.round(fps) + " fps" : "") +
      (size === "1920x1080" ? tr("（默认）") : "");
    this.fillOptions(select, [[saved, label(saved)]], saved);
    select.setAttribute("aria-busy", "true");
    const modes = (await invoke("list_camera_modes", { camera }).catch(() => null)) || [];
    if (run !== this.modeRun) return;
    select.removeAttribute("aria-busy");
    if (!modes.length) return;
    const options = modes.map(([w, h, fps]) => [w + "x" + h, label(w + "x" + h, fps)]);
    // The menu may have been used while the camera was being read.
    const wanted = this.resolutions[camera] || "1920x1080";
    this.fillOptions(select, options, options.some(([size]) => size === wanted) ? wanted : options[0][0]);
    select.onchange();
  }
  async populateDevices(initial = false) {
    const run = ++this.deviceRun;
    const kinds = [["camera", "系统默认摄像头"], ["microphone", "系统默认麦克风"]];
    const fill = (kind, label, devices, value) => this.fillOptions(
      this.controls[kind], (devices?.[kind] || []).map((name) => [name, name]), value, label,
    );
    for (const [kind, label] of kinds) {
      if (initial) fill(kind, label, deviceList, this.current[kind]);
      this.controls[kind].setAttribute("aria-busy", "true");
    }
    try {
      const list = await fetchDevices();
      if (run !== this.deviceRun) return;
      // The cached options are usable while enumeration is in progress.
      for (const [kind, label] of kinds) fill(kind, label, list, this.controls[kind].value);
    } catch {
      if (run === this.deviceRun) toast("未能更新设备列表，重新打开设置可重试。");
    } finally {
      if (run === this.deviceRun)
        for (const [kind] of kinds) this.controls[kind].removeAttribute("aria-busy");
    }
  }
  async fillKey(reveal = false) {
    const version = ++this.keyVersion;
    if (this.editedKeys.has(this.api)) return;
    const key = await invoke("project_key", { reveal, service: this.api, url: id("api-url").value }).catch(() => "");
    if (version === this.keyVersion) {
      this.inherited = !!key;
      id("api-key").value = key;
    }
  }
  showKey(on) {
    if (this.inherited && !on) id("api-key").value = "••••••••••••";
    id("api-key").type = on ? "text" : "password";
    this.fillKey(on);
    id("reveal-key").setAttribute(
      "aria-label",
      tr(on ? "隐藏密钥" : "显示密钥"),
    );
    id("reveal-key").setAttribute("aria-pressed", String(on));
  }
  showApi() {
    const api = this.draftApis[this.api];
    id("chat-provider-field").hidden = this.api !== "chat";
    id("speech-provider-field").hidden = this.api === "chat";
    if (api.provider) id("speech-provider").value = api.provider;
    id("api-url").value = api.url;
    id("api-model").value = api.model;
    id("api-key").value = this.draftKeys[this.api] || "";
    this.inherited = false;
    this.modelMode();
    this.showKey(false);
    id("api-feedback").textContent = "";
  }
  captureApi() {
    this.draftApis[this.api] = {
      ...this.draftApis[this.api],
      url: id("api-url").value.trim(),
      model: id("api-model").disabled ? "" : id("api-model").value.trim(),
    };
    this.draftKeys[this.api] = this.inherited ? "" : id("api-key").value.trim();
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
      return tr("请输入有效的 HTTPS Base URL。本机服务也可使用 HTTP。");
    }
    if (!model && this.draftApis[type].provider !== "deepseek")
      return tr("请填写模型名称。");
    return "";
  }
  // Settings that explain behaviour, never names, prompts, addresses or keys.
  diagnosticSettings() {
    const p = this.current;
    const lines = [
      `language ${p.language}, theme ${p.theme}, motion ${p.motion}`,
      `camera ${p.camera || "default"}, view ${p.viewMode}, turn ${p.viewTurn}, image ${p.imageStyle}, auto exposure ${p.autoExposure}`,
      `resolutions ${JSON.stringify(p.resolutions || {})}`,
      `microphone ${p.microphone || "default"}`,
      `speak ${p.speak}, follow-up ${p.followUp}, rate ${p.rate}, volume ${p.volume}`,
      `custom wake word ${!!p.customWake.trim()}, trained wake profiles ${(p.wakeProfiles || []).length}`,
      `tutor profiles ${p.configs.length}`,
      `updates automatic ${p.updateAutomatic}, source ${p.updateSource}`,
    ];
    for (const type of apiTypes) {
      const api = p.apis[type];
      lines.push(`${type}: ${isOfficial(api.url) ? "official" : api.provider || chatProvider(api.url)}, model ${api.model || "default"}`);
    }
    return lines.join("\n");
  }
  async exportDiagnostics() {
    const button = id("export-diagnostics");
    button.disabled = true;
    try {
      await invoke("export_diagnostics", { settings: this.diagnosticSettings() });
      await askChoice("诊断日志已导出",
        "文件已保存到“下载”文件夹并为你选中。遇到问题时，可以把这个 zip 文件发给开发者帮助排查。",
        "知道了", "");
    } catch (e) {
      await askChoice("无法导出诊断日志", String(e), "知道了", "");
    } finally {
      button.disabled = false;
    }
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
        switchPrefs.includes(key)
          ? ctrl.selected
          : ["rate", "volume"].includes(key)
            ? Number(ctrl.value)
            : ctrl.value.trim();
    values.nickname ||= "本地用户";
    if (values.voice === "custom")
      values.voice = id("other-voice").value.trim();
    return { ...values, resolutions: { ...this.resolutions }, wakeProfiles: (this.wakeProfiles || []).filter((p) => [values.zh, values.en, values.customWake].some((s) => s.toLowerCase() === p.phrase.toLowerCase())), configs: this.configs, tutorProfiles: 2, apis: this.draftApis };
  }
  async save() {
    const saveButton = id("save-settings");
    if (saveButton.disabled) return;
    id("save-note").classList.remove("saved");
    const empty = this.configs.find((c) => !c.prompt.trim());
    if (empty) {
      this.controls.configName.value = empty.name;
      this.showConfig();
      this.tab("chat");
      id("config-prompt").focus();
      id("save-note").textContent = tr("请填写系统提示词。");
      return;
    }
    if (
      this.controls.voice.value === "custom" &&
      !id("other-voice").value.trim()
    ) {
      this.tab("voice");
      id("other-voice").focus();
      id("save-note").textContent = tr("请填写音色 ID。");
      return;
    }
    this.captureApi();
    if (
      !/^[\u4e00-\u9fff]{1,12}$/u.test(this.controls.zh.value.trim()) ||
      !/^[A-Za-z]+(?: [A-Za-z]+){0,4}$/.test(this.controls.en.value.trim())
    ) {
      this.tab("voice");
      id("save-note").textContent = tr(
        "中文唤醒词用 1–12 个汉字，英文用 1–5 个单词。",
      );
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
    try {
      if (!(await space.saveLimit())) return;
    } catch (err) {
      this.tab("storage");
      id("save-note").textContent = uiError(err);
      return;
    }
    const next = structuredClone(this.values());
    const keys = { ...this.draftKeys };
    const edits = [...this.editedKeys];
    const revision = this.keyVersion;
    saveButton.disabled = true;
    try {
      if (["zh", "en", "customWake"].some((k) => next[k] !== this.current[k])) {
        try {
          await invoke("validate_wake_words", { zh: next.zh, en: next.en, custom: next.customWake });
        } catch (err) {
          this.tab("voice");
          id("save-note").textContent = uiError(err);
          return;
        }
      }
      for (const service of edits)
        await invoke("save_service_key", { service, url: next.apis[service].url, key: keys[service] });
    } catch (err) {
      id("save-note").textContent = uiError(err);
      return;
    } finally {
      saveButton.disabled = false;
    }
    const previous = this.current;
    this.current = next;
    this.keys = keys;
    this.wakeProfiles = next.wakeProfiles;
    this.training.summary();
    const saved = storeLocal("prefs", this.current);
    this.onSave(this.current, previous);
    if (this.dialog.open && revision === this.keyVersion && edits.length) {
      this.editedKeys.clear();
      this.showKey(false);
    }
    id("save-note").classList.toggle("saved", saved);
    id("save-note").textContent = tr(saved ? "设置已保存" : "本机存储不可用，设置在本次打开期间有效。");
    const custom = next.customWake;
    if (custom && custom !== previous.customWake && this.dialog.open && !this.training.trained().length &&
        await askChoice("要训练新的唤醒词吗？",
          tr("训练「{phrase}」后，小派能更可靠地听出你的声音。", { phrase: custom }), "去训练", "稍后")) {
      this.tab("voice");
      this.training.open();
    }
  }
}
