"use strict";
let prefs = readPrefs(),
  live = false,
  started = 0,
  clockTimer,
  pending = null,
  toastTimer;
let serial = 0,
  session = 0,
  turn = 0,
  textJob = 0,
  followTimer,
  statusText = "",
  operation = Promise.resolve();
let endpoint = 0,
  receipt = 0,
  firstText = null,
  firstAudio = true,
  example = false;
const player = new SpeechPlayer();
// Markdown and formulas, then ==highlights== outside formulas and code.
function renderReply(node, text) {
  renderRichText(node, text);
  const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT, {
    acceptNode: (n) => n.parentElement.closest(".katex, code, pre") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
  });
  const found = [];
  while (walker.nextNode()) if (walker.currentNode.data.includes("==")) found.push(walker.currentNode);
  for (const textNode of found) {
    const parts = textNode.data.split(/==([^=\n]+?)==/);
    if (parts.length < 3) continue;
    textNode.replaceWith(...parts.map((part, i) => {
      if (i % 2 === 0) return document.createTextNode(part);
      const mark = document.createElement("mark");
      mark.textContent = part;
      return mark;
    }));
  }
  requestAnimationFrame(() => fitFormulas(node));
}
// A display formula wider than its reply is scaled down to fit instead of scrolling.
function fitFormulas(node) {
  for (const block of node.querySelectorAll(".katex-display")) {
    block.style.fontSize = "";
    block.classList.remove("too-wide");
    const over = () => block.clientWidth && block.scrollWidth > block.clientWidth + 1;
    // Spacing and rounding do not shrink exactly with the font, so measure again.
    for (let size = 1, step = 0; step < 3 && size > 0.5 && over(); step++) {
      size = Math.max(0.5, (size * block.clientWidth * 0.99) / block.scrollWidth);
      block.style.fontSize = size.toFixed(3) + "em";
    }
    // Still too wide at the smallest readable size: scroll rather than cut it off.
    if (block.scrollWidth > block.clientWidth + 1) block.classList.add("too-wide");
  }
}
let fitTimer;
addEventListener("resize", () => {
  clearTimeout(fitTimer);
  fitTimer = setTimeout(() => document.querySelectorAll(".messages .rich-text").forEach(fitFormulas), 150);
});
// Voice wake pauses while StudyPal speaks, so its own voice cannot wake it.
player.onActivity = (speaking) => {
  if (live && session) control(speaking ? "speaking" : "quiet").catch(() => {});
  layout(); // The send button stops the read-aloud while it plays.
};
let liveReadAloud = loadLocal("liveReadAloud", true) !== false;
let gestureWake = loadLocal("gestureWake", true) !== false;
let mutedTurn = -1;
const composerMotion = new ComposerMotion();
const slots = { camera: { state: "off" }, microphone: { state: "off" } };
function status(message) {
  statusText = message;
  composerMotion.listen(live && message === "聆听中");
  id("status").textContent = uiError(message);
  if (message && id("conversation-head").hidden) toast(message);
}
// The camera preview is drawn on a canvas, and each decoded frame is released as soon
// as it is shown. As <img> data URLs, every frame stayed in the WebView's image cache,
// which grew by hundreds of megabytes within a minute. Frames that arrive while one is
// still decoding replace each other, so a busy page skips frames instead of queueing.
let previewNext = null,
  previewBusy = false,
  previewGeneration = 0;
// Drawn on the CPU: a GPU canvas left a texture per frame in the GPU process.
const previewContext = (el) => el.getContext("2d", { willReadFrequently: true });
function showPreview(url) {
  const el = id("camera-video");
  previewNext = url;
  if (!url) {
    previewGeneration++;
    delete el.dataset.live;
    el.hidden = true;
    previewContext(el).clearRect(0, 0, el.width, el.height);
    return;
  }
  if (!previewBusy) drawPreview();
}
async function drawPreview() {
  previewBusy = true;
  while (previewNext) {
    const url = previewNext,
      generation = previewGeneration;
    previewNext = null;
    try {
      const bytes =
        typeof url === "string"
          ? Uint8Array.from(atob(url.slice(url.indexOf(",") + 1)), (c) => c.charCodeAt(0))
          : url;
      const frame = await createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
      const el = id("camera-video");
      if (generation === previewGeneration) {
        if (el.width !== frame.width || el.height !== frame.height) {
          el.width = frame.width;
          el.height = frame.height;
        }
        previewContext(el).drawImage(frame, 0, 0);
        el.dataset.live = "";
        el.hidden = false;
      }
      frame.close();
    } catch {
      // A damaged frame is skipped; the next one follows within a fraction of a second.
    }
  }
  previewBusy = false;
}
function runInOrder(fn) {
  const task = operation.then(fn);
  operation = task.catch(() => {});
  return task;
}
const chats = new Map(),
  deferredRefresh = new Set(),
  scheme = window.matchMedia("(prefers-color-scheme: dark)");
const makeId = () =>
  globalThis.crypto?.randomUUID?.() ||
  String(Date.now()) + "-" + Math.random().toString(36).slice(2);
function makeChat() {
  return { id: makeId(), title: "新对话", updated: Date.now(), messages: [] };
}
function storedChats() {
  return [...chats.values()];
}
async function refreshHistory() {
  const list = await invoke("list_conversations");
  const active = current;
  chats.clear();
  for (const item of list) chats.set(item.id, item);
  if (chatWrites.has(active) && !chatWrites.get(active).saved)
    chats.set(active.id, active);
  if (id("sidebar").opened) renderHistory();
}
let current = makeChat();
function toast(message) {
  id("toast").textContent = uiError(message);
  id("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (id("toast").hidden = true), 2600);
}
function persist() {
  current.updated = Date.now();
  chats.set(current.id, current);
  saveChat(current, live).catch(err => toast(String(err)));
  if (id("sidebar").opened) renderHistory();
}
function applyPrefs() {
  document.documentElement.dataset.theme =
    prefs.theme === "system"
      ? scheme.matches
        ? "dark"
        : "light"
      : prefs.theme;
  document.documentElement.dataset.motion = prefs.motion;
  for (const element of document.querySelectorAll(
    "md-menu,md-dialog,md-outlined-select",
  )) {
    element.quick = reduceMotion();
  }
  const nickname =
    prefs.nickname === "本地用户" ? tr("本地用户") : prefs.nickname;
  id("profile-name").textContent = nickname;
  id("avatar").textContent = Array.from(nickname)[0] || tr("我");
}
scheme.addEventListener("change", applyPrefs);
matchMedia("(prefers-reduced-motion: reduce)").addEventListener(
  "change",
  applyPrefs,
);
applyPrefs();
const settings = new PreferencesPanel(prefs, (next, previous) => {
  updates.configure(next).catch((err) => toast(uiError(err)));
  prefs = next;
  models.load();
  if (uiLanguage !== next.language) setLanguage(next.language);
  applyPrefs();
  if (live) {
    const cameraOff = slots.camera.state === "off",
      micOff = slots.microphone.state === "off";
    const cloudChanged =
      JSON.stringify(cloudOptions(next, settings.keys)) !== activeConfig;
    if (cloudChanged || next.zh !== previous.zh || next.en !== previous.en || next.customWake !== previous.customWake ||
      JSON.stringify(next.wakeProfiles) !== JSON.stringify(previous.wakeProfiles)) {
      restartLive(cameraOff, micOff);
    } else {
      if (!cameraOff && cameraValue(next) !== cameraValue(previous))
        setDevice("camera", true);
      if (!micOff && next.microphone !== previous.microphone)
        setDevice("microphone", true);
    }
  }
});
let activeConfig = "";
// Everything that needs the camera to reopen when it changes.
function cameraOptions(p) {
  return {
    camera: p.camera,
    resolution: p.resolutions[p.camera] || "",
    // Degrees to turn the whole picture, or empty to look for the page in it.
    whole_view: p.viewMode === "whole" ? p.viewTurn : "",
    image_style: p.imageStyle,
    auto_exposure: p.autoExposure ? "on" : "off",
  };
}
const cameraValue = (p) => Object.values(cameraOptions(p)).join("\n");
function control(action, value = "", attachments = []) {
  return invoke("sensor_command", {
    id: session,
    turn,
    action,
    value,
    attachments,
  });
}
function renderDevices() {
  const camera = slots.camera,
    mic = slots.microphone;
  const hasPreview =
    camera.state === "on" && "live" in id("camera-video").dataset;
  id("camera-video").hidden = !hasPreview;
  id("paper-demo").hidden = !example;
  id("camera-empty").hidden = hasPreview || example;
  id("camera-msg").textContent = tr(
    camera.state === "error"
      ? "摄像头暂不可用"
      : camera.state === "off"
        ? "摄像头已关闭"
        : "正在准备纸面画面…",
  );
  id("camera-help").textContent = uiError(
    camera.error || "可以开启摄像头，或使用示例题面。",
  );
  id("camera-video").title = camera.name || "";
  if (camera.state !== "on") id("camera-mode").textContent = "";
  for (const [kind, label, key] of [
    ["camera", "摄像头", "toggle-camera"],
    ["microphone", "麦克风", "toggle-mic"],
  ]) {
    const s = slots[kind],
      on = s.state === "on",
      waiting = s.state === "opening" || s.state === "closing";
    const b = id(key);
    b.disabled = waiting;
    b.classList.toggle("device-off", !on);
    b.setAttribute("aria-pressed", String(on));
    b.title = tr(waiting ? "正在切换" + label : (on ? "关闭" : "开启") + label);
    b.setAttribute("aria-label", b.title);
    const glyph = kind === "camera" ? "camera" : "mic";
    b.replaceChildren(icon(on || waiting ? glyph : glyph + "-off"));
  }
  id("mic-state").textContent =
    mic.state === "on"
      ? tr("麦克风已开启 · {name}", { name: mic.name })
      : mic.state === "error"
        ? tr("麦克风不可用")
        : mic.state === "opening"
          ? tr("正在打开麦克风")
          : tr("麦克风已关闭");
  id("mic-state").title = uiError(mic.error || "");
  id("mic-meter").hidden = mic.state !== "on";
  id("live-note").disabled = mic.state !== "on";
  renderSpeaker();
  renderGesture();
  id("app").classList.toggle("mic-active", live && mic.state === "on");
}
function renderGesture() {
  const button = id("toggle-gesture");
  button.classList.toggle("device-off", !gestureWake);
  button.setAttribute("aria-pressed", String(gestureWake));
  button.title = tr(gestureWake ? "关闭指尖停留唤醒" : "开启指尖停留唤醒（1.5 秒）");
  button.replaceChildren(icon(gestureWake ? "pointing" : "pointing-off"));
}
function renderSpeaker() {
  const button = id("toggle-tts");
  button.classList.toggle("device-off", !liveReadAloud);
  button.setAttribute("aria-pressed", String(liveReadAloud));
  button.setAttribute("aria-label", tr("朗读回复"));
  button.title = tr(liveReadAloud ? "关闭回复朗读" : "开启回复朗读");
  button.replaceChildren(icon(liveReadAloud ? "volume" : "volume-off"));
}
function toggleSpeaker() {
  if (!live) return;
  const tag = session, enabled = !liveReadAloud;
  liveReadAloud = enabled;
  storeLocal("liveReadAloud", enabled);
  if (!enabled) {
    mutedTurn = turn;
    player.stop(true);
    if (statusText === "小派正在讲解") status("");
  }
  renderSpeaker();
  runInOrder(() => {
    if (session === tag) return control(enabled ? "tts_on" : "tts_off");
  }).catch((err) => {
    if (session === tag) status(String(err));
  });
}
function setDevice(kind, on) {
  const action = (kind === "camera" ? "camera" : "mic") + (on ? "_on" : "_off");
  slots[kind] = { state: on ? "opening" : "closing" };
  if (kind === "camera") {
    example = false;
    showPreview(null);
  }
  renderDevices();
  const tag = session;
  const value = kind === "camera" ? cameraValue(prefs) : prefs[kind];
  control(action, value).catch((err) => {
    if (session === tag) {
      slots[kind] = { state: "error", error: String(err) };
      renderDevices();
    }
  });
}
function tick() {
  const seconds = Math.floor((Date.now() - started) / 1000);
  id("elapsed").textContent =
    String(Math.floor(seconds / 60)).padStart(2, "0") +
    ":" +
    String(seconds % 60).padStart(2, "0");
}
let saveCamera = true;
let sceneFiles = [],
  typedFiles = [],
  typedQueue = [];
function clearSelection() {
  sceneFiles = [];
  endpoint = 0;
  receipt = 0;
}
function resetTurn() {
  clearTimeout(followTimer);
  player.stop();
  settleSteps(pending?.message);
  pending = null;
  firstText = null;
  firstAudio = true;
  clearSelection();
}
function cancelText() {
  if (textJob) {
    invoke("cancel_text", { id: textJob }).catch(() => {});
    textJob = 0;
  }
  resetTurn();
}
// Release the capture process before collecting enrollment audio. Its tutor
// event handler ignores the retired session until the wizard closes.
async function pauseForWakeTraining() {
  if (!live) return () => {};
  const previous = { cameraOff: slots.camera.state === "off", micOff: slots.microphone.state === "off" };
  const paused = (session = ++serial);
  cancelText();
  const resume = () => {
    if (live && session === paused) restartLive(previous.cameraOff, previous.micOff);
  };
  try {
    await runInOrder(() => invoke("stop_session"));
  } catch (err) {
    resume();
    throw err;
  }
  return resume;
}
function restartLive(cameraOff = false, micOff = false) {
  cancelText();
  const tag = (session = ++serial);
  turn = 0;
  mutedTurn = -1;
  typedFiles = [];
  typedQueue = [];
  example = false;
  slots.camera = { state: cameraOff ? "off" : "opening" };
  slots.microphone = { state: micOff ? "off" : "opening" };
  showPreview(null);
  id("mic-meter").value = 0;
  const options = cloudOptions(prefs, settings.keys);
  activeConfig = JSON.stringify(options);
  const config = {
    options: { ...options, language: uiLanguage },
    conversation_id: current.id,
    ...cameraOptions(prefs),
    microphone: prefs.microphone,
    camera_off: cameraOff,
    mic_off: micOff,
    tts_off: !liveReadAloud,
    gesture_wake: gestureWake,
    custom_wake: prefs.customWake,
    wake_profiles: prefs.wakeProfiles,
  };
  layout();
  renderMessages();
  renderDevices();
  status("正在连接学习设备…");
  runInOrder(async () => {
    if (session !== tag) return;
    await historyQueue;
    await models.settle();
    if (session !== tag) return;
    // Camera preview frames arrive as raw JPEG bytes.
    const frames = new Channel();
    frames.onmessage = (frame) => {
      if (session !== tag || slots.camera.state !== "on") return;
      showPreview(frame);
      if (id("camera-empty").hidden === false) renderDevices();
    };
    const startedSession = await invoke("start_session", {
      id: tag,
      zh: prefs.zh,
      en: prefs.en,
      config,
      frames,
    });
    if (session === tag) saveCamera = startedSession?.save_camera !== false;
  }).catch((err) => {
    if (session === tag) {
      endStudy(false);
      status(String(err));
    }
  });
}
async function beginStudy() {
  if (live) return;
  if (models.model && !models.model.image) {
    toast("这个模型看不了图，请先换一个再开始学习。");
    models.open();
    return;
  }
  player.unlock().catch((err) => {
    if (live) toast(String(err));
  });
  live = true;
  updates.sessionChanged();
  started = Date.now();
  tick();
  clockTimer = setInterval(tick, 1000);
  if (current.title === "新对话") current.title = "纸上学习";
  persist();
  restartLive();
}
function endStudy(record = true) {
  if (!live) return;
  live = false;
  session = 0;
  clearInterval(clockTimer);
  cancelText();
  models.paint();
  runInOrder(() => invoke("stop_session")).catch((err) => toast(String(err))).finally(() => updates.sessionChanged());
  slots.camera = { state: "off" };
  slots.microphone = { state: "off" };
  showPreview(null);
  example = false;
  if (record) {
    current.messages.push({
      role: "event",
      text: "实时学习已结束 · " + id("elapsed").textContent,
    });
    persist();
  }
  status("");
  layout();
  renderMessages();
  renderDevices();
}
function closeSidebar(focus = true) {
  dismissHistoryMenus();
  const drawer = id("sidebar");
  drawer.opened = false;
  drawer.classList.remove("is-open");
  drawer.inert = true;
  id("menu").setAttribute("aria-expanded", "false");
  id("workspace").inert = false;
  document.querySelector(".topbar").inert = false;
  if (focus) id("menu").focus();
}
function openSidebar() {
  historyWork(refreshHistory).catch(err => toast(String(err)));
  renderHistory();
  const drawer = id("sidebar");
  drawer.inert = false;
  drawer.classList.add("is-open");
  drawer.opened = true;
  id("menu").setAttribute("aria-expanded", "true");
  id("workspace").inert = true;
  document.querySelector(".topbar").inert = true;
  id("close-menu").focus();
}
function chatTitle(chat) {
  return !chat.named &&
    !(chat.messages?.some((m) => m.role === "user") ?? chat.hasUser) &&
    ["新对话", "纸上学习"].includes(chat.title)
    ? tr(chat.title)
    : chat.title;
}
function renderHistory() {
  const nav = id("history");
  nav.replaceChildren();
  const items = [...chats.values()].sort((a, b) => b.updated - a.updated);
  if (!items.length) {
    const p = document.createElement("p");
    p.className = "history-empty";
    p.textContent = tr("开始对话后，会在这里找到记录。");
    nav.append(p);
    return;
  }
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  let group = "";
  for (const item of items) {
    const bucket =
      item.updated >= today.getTime()
        ? "今天"
        : item.updated >= yesterday.getTime()
          ? "昨天"
          : "更早";
    if (bucket !== group) {
      const h = document.createElement("div");
      h.className = "history-date";
      h.textContent = tr(bucket);
      nav.append(h);
      group = bucket;
    }
    const b = document.createElement("md-list-item");
    b.type = "button";
    b.className = "history-link";
    const headline = document.createElement("span");
    headline.className = "history-title";
    headline.slot = "headline";
    headline.textContent = b.title = chatTitle(item);
    b.append(headline);
    b.setAttribute("aria-current", String(item.id === current.id));
    b.onclick = () => switchChat(item.id);
    const row = document.createElement("div");
    row.className = "history-item";
    row.classList.toggle("selected", item.id === current.id);
    const more = document.createElement("md-icon-button");
    more.className = "icon-btn history-more";
    more.append(icon("more"));
    more.setAttribute(
      "aria-label",
      tr("{name}的操作", { name: chatTitle(item) }),
    );
    more.setAttribute("aria-expanded", "false");
    const actions = document.createElement("md-menu");
    actions.className = "history-actions";
    const rename = menuItem(tr("重命名"), "pen");
    rename.onclick = () => {
      dismissHistoryMenus();
      askName("重命名对话", chatTitle(item), 80, async (name) => {
        const updated = Date.now();
        try {
          await historyWork(() => invoke("rename_conversation", { id: item.id, title: name, updated }));
        } catch { return "保存失败，请重试。"; }
        const rename = { title: name, named: true, updated };
        Object.assign(item, rename);
        if (chats.has(item.id)) Object.assign(chats.get(item.id), rename);
        if (current.id === item.id) Object.assign(current, rename);
        renderHistory();
        layout();
      });
    };
    const remove = menuItem(tr("删除对话"), "trash");
    remove.onclick = () => deleteChat(item.id);
    actions.append(rename, remove);
    bindMenu(more, actions);
    row.append(b, more, actions);
    nav.append(row);
  }
}
function dismissHistoryMenus() {
  for (const menu of document.querySelectorAll(".history-actions"))
    menu.open = false;
}
async function deleteChat(chatId) {
  try {
    await historyWork(() => invoke("delete_conversation", { id: chatId }));
  } catch { toast("删除失败，请重试。"); return; }
  forgetChat(chatId);
  id("new-chat").focus();
}
function forgetChat(chatId) {
  if (current.id === chatId) {
    endStudy(false);
    cancelText();
    current = makeChat();
    models.load();
    usage.load();
    id("prompt").value = "";
    clearDraft();
    status("");
    layout();
    renderMessages();
  }
  chats.delete(chatId);
  for (const [id, file] of fileMemory) if (file.chat === chatId) fileMemory.delete(id);
  renderHistory();
}
let navigation = 0;
async function switchChat(nextId) {
  const visit = ++navigation;
  if (nextId !== current.id) {
    let next = makeChat();
    if (nextId) {
      try { next = await historyWork(() => readChat(chats.get(nextId))); }
      catch (err) { toast(String(err)); return; }
      if (visit !== navigation || !chats.has(nextId)) return;
    }
    const finishedChat = current.id;
    deferredRefresh.delete(current.id);
    endStudy();
    cancelText();
    // Both New Chat and a history selection come here. Queue the finish
    // signal after endStudy has queued its final save for the old chat.
    historyWork(() => invoke("memory_finish", { id: finishedChat })).catch(() => {});
    status("");
    current = next;
    models.load();
    usage.load();
    id("prompt").value = "";
    clearDraft();
  }
  closeSidebar(false);
  layout();
  renderMessages();
  id("prompt").focus();
}
const messageNodes = new WeakMap();
let renderedChat, renderedCount = 0;
// Follow the newest message until the person scrolls up to read something earlier.
let followLog = true;
function scrollToEnd() {
  const log = id("messages");
  if (followLog) log.scrollTop = log.scrollHeight;
}
id("messages").addEventListener("scroll", () => {
  const log = id("messages");
  followLog = log.scrollHeight - log.clientHeight - log.scrollTop < 40;
});
// Formulas, tables and images can grow a message after it is drawn.
const messageResize = new ResizeObserver(scrollToEnd);
function renderMessages() {
  const log = id("messages"),
    desired = [];
  const sameChat = renderedChat === current.id;
  // A new question or reply always brings the end of the conversation into view.
  if (!sameChat || current.messages.length > renderedCount) followLog = true;
  renderedChat = current.id;
  renderedCount = current.messages.length;
  if (live && !current.messages.length) {
    const intro = document.createElement("div");
    intro.className = "live-intro";
    const mark = document.createElement("img");
    mark.src = "assets/mark.svg";
    mark.alt = "";
    intro.append(
      mark,
      document.createTextNode(
        tr("指着题目说「{wake}」，也可以在下方输入问题。", {
          wake: uiLanguage === "en" ? prefs.en : prefs.zh,
        }),
      ),
    );
    desired.push(intro);
  }
  for (const [index, message] of current.messages.entries()) {
    const previous = current.messages[index - 1];
    if (previous) desired.push(...usage.rowsAfter(previous, message));
    const cached = messageNodes.get(message);
    if (cached && cached.language === uiLanguage) {
      if (cached.body && cached.text !== message.text) {
        renderReply(cached.body, message.text);
        cached.text = message.text;
      }
      paintReply(message, cached);
      desired.push(cached.row);
      continue;
    }
    if (message.role === "event") {
      const p = document.createElement("p");
      p.className = "session-event";
      const ended = /^实时学习已结束 · (.+)$/.exec(message.text);
      p.textContent = ended
        ? tr("实时学习已结束 · {time}", { time: ended[1] })
        : message.text;
      messageNodes.set(message, { row: p, language: uiLanguage });
      desired.push(p);
      continue;
    }
    const row = document.createElement("div");
    row.className = "message " + message.role;
    if (message.role === "assistant") {
      const mark = document.createElement("img");
      mark.src = "assets/mark.svg";
      mark.alt = tr("小派");
      row.append(mark);
    }
    const body = document.createElement("div");
    body.className = "bubble rich-text";
    renderReply(body, message.text);
    showMessageFiles(row, message.attachments);
    row.append(body);
    let actions = null;
    if (message.role === "assistant") row.append((actions = replyActions(message)));
    if (sameChat && !cached && !reduceMotion()) {
      row.classList.add("arrive");
      row.addEventListener(
        "animationend",
        () => row.classList.remove("arrive"),
        { once: true },
      );
    }
    const drawn = { row, body, actions, text: message.text, language: uiLanguage };
    messageNodes.set(message, drawn);
    paintReply(message, drawn);
    messageResize.observe(row);
    desired.push(row);
  }
  if (current.messages.length) desired.push(...usage.rowsAfter(current.messages.at(-1)));
  if (pending && !pending.message) {
    const p = document.createElement("p");
    p.className = "thinking-label";
    p.textContent = tr("小派正在想…");
    desired.push(p);
  }
  syncChildren(log, desired);
  scrollToEnd();
}
// A reply's steps come before its text, and may be all it has so far.
function paintReply(message, { row, body, actions }) {
  if (message.role !== "assistant") return;
  if (message.steps?.length) {
    const box = paintSteps(message);
    if (box.parentElement !== row) body.before(box);
  }
  body.hidden = !message.text;
  actions.hidden = message === pending?.message;
}
function layout() {
  if (!pending && deferredRefresh.delete(current.id))
    refreshPeerChat(current.id).catch(err => toast(String(err)));
  const thread = current.messages.length > 0;
  id("app").classList.toggle("in-live", live);
  id("app").classList.toggle("with-messages", thread);
  id("app").classList.toggle("thinking", !!pending);
  id("camera-panel").hidden = id("pane-divider").hidden = !live;
  id("welcome").hidden = thread || live;
  const suggestions = id("suggestions");
  suggestions.hidden = thread || live;
  if (!suggestions.hidden) {
    const hasDraft = !!importing || !!draftFiles.length || !!id("prompt").value.trim();
    for (const button of suggestions.children) button.disabled = hasDraft;
  }
  id("messages").hidden = !thread && !live;
  id("conversation-head").hidden = !thread && !live;
  id("conversation-title").textContent = live
    ? tr("学习对话")
    : chatTitle(current);
  id("start-live").hidden = live;
  id("live-note").hidden = !live;
  // While StudyPal answers or reads aloud, the send button stops it.
  const send = id("send"), stopping = answering();
  if (send.classList.contains("stopping") !== stopping) {
    send.classList.toggle("stopping", stopping);
    send.replaceChildren(icon(stopping ? "stop" : "up"));
  }
  const label = tr(stopping ? "停止回答" : "发送消息");
  send.title = label;
  send.setAttribute("aria-label", label);
  send.disabled = !stopping &&
    ((!id("prompt").value.trim() && !draftFiles.length) || !!importing);
  id("attach").disabled = !!pending || !!importing;
}
function addUser(question, files = [], anchor) {
  if (!current.named && !current.messages.some((m) => m.role === "user"))
    current.title = Array.from(question).slice(0, 24).join("");
  current.messages.push({
    role: "user",
    text: question,
    attachments: rememberFiles(current.id, files),
  });
  if (anchor) messageKeys.set(current.messages.at(-1), { id: anchor, anchor });
  pending = {};
  persist();
  layout();
  renderMessages();
}
function showTiming(message) {
  const values = id("timing-values");
  values.replaceChildren();
  for (const [key, label] of [
    ["end", "句尾判定"],
    ["caption", "首条字幕"],
    ["voice", "预计起声"],
    ["total", "生成完成"],
  ]) {
    const ms = message.timing?.[key];
    if (!Number.isFinite(ms)) continue;
    const dt = document.createElement("dt"),
      dd = document.createElement("dd");
    dt.textContent = tr(label);
    dd.textContent = Math.round(ms) + " ms";
    values.append(dt, dd);
  }
  if (!values.childElementCount) values.textContent = tr("此回复没有耗时记录");
  id("timing-dialog").show();
}
id("close-timing").onclick = () => id("timing-dialog").close();
function replyActions(message) {
  const group = document.createElement("div");
  group.className = "reply-actions";
  const more = document.createElement("md-icon-button");
  more.title = tr("回复选项");
  more.setAttribute("aria-label", more.title);
  more.append(icon("more"));
  const menu = document.createElement("md-menu"),
    item = menuItem(tr("查看耗时"), "time");
  item.onclick = () => showTiming(message);
  menu.append(item);
  group.append(more, menu);
  bindMenu(more, menu);
  return group;
}
// The reply of the running turn, added with its first step or its first sentence.
function replyMessage() {
  if (!pending) pending = {};
  if (!pending.message) {
    pending.message = { role: "assistant", text: "", timing: {} };
    if (endpoint > 0) pending.message.timing.end = endpoint;
    current.messages.push(pending.message);
  }
  return pending.message;
}
function answerEvent(kind, d) {
  if (kind === "stage") {
    status(d.text);
    return;
  }
  if (kind === "usage") {
    usage.add(d);
    return;
  }
  if (kind === "context") {
    usage.setContext(d);
    return;
  }
  if (["reasoning", "reasoning_done", "tool_started", "tool_finished"].includes(kind)) {
    stepEvent(kind, d);
    return;
  }
  if (kind === "answer") {
    settleSteps(replyMessage(), "done");
    pending.message.text += d.text;
    firstText ??= d.ms;
    pending.message.timing.caption = firstText;
    persist();
    renderMessages();
    return;
  }
  if (kind === "audio") {
    if (live && (!liveReadAloud || mutedTurn === turn)) return;
    const delay = player.play(d.data, prefs);
    if (firstAudio) {
      firstAudio = false;
      status("小派正在讲解");
      if (pending?.message)
        pending.message.timing.voice = Math.round(
          Math.max(d.ms, receipt ? endpoint + performance.now() - receipt : 0) +
            delay,
        );
    }
  }
}
function finishTurn() {
  settleSteps(pending?.message);
  if (pending?.message && receipt) {
    pending.message.timing.total = Math.round(
      endpoint + performance.now() - receipt,
    );
    persist();
  }
  pending = null;
  usage.finish();
  layout();
  renderMessages();
  const tag = session,
    n = turn;
  player.finished(() => {
    if (
      live &&
      tag === session &&
      n === turn &&
      slots.microphone.state === "on" &&
      prefs.followUp
    ) {
      followTimer = setTimeout(async () => {
        if (session !== tag || turn !== n) return;
        try {
          await control("follow");
        } catch {
          return;
        }
        if (session !== tag || turn !== n) return;
        status("可以直接追问，或继续做题。");
        followTimer = setTimeout(() => {
          if (session === tag && turn === n) status("");
        }, 7000);
      }, 350);
    } else status(live ? "可以继续输入问题" : "");
  });
}
// True while a reply is generated, or read aloud with nothing new to send.
function answering() {
  const draft = !!id("prompt").value.trim() || draftFiles.length > 0;
  return !!pending || (player.active && !draft);
}
// The turn whose remaining answer the person stopped. Its late events are dropped.
let stoppedTurn = -1;
function stopAnswer() {
  if (!answering()) return;
  if (live) {
    stoppedTurn = turn;
    mutedTurn = turn;
    const tag = session;
    control("stop").catch((err) => {
      if (session === tag) status(String(err));
    });
  } else if (textJob) {
    invoke("cancel_text", { id: textJob }).catch(() => {});
    textJob = 0;
  }
  resetTurn();
  usage.finish(true);
  persist();
  status(live ? "已停止回答，可以继续提问" : "已停止回答");
  layout();
  renderMessages();
}
function errorReply(error) {
  player.stop();
  if (pending?.message?.steps) {
    settleSteps(pending.message);
    persist();
  }
  pending = null;
  status(String(error));
  layout();
  renderMessages();
}
async function submitChat(event) {
  event?.preventDefault();
  const input = id("prompt").value.trim(),
    files = draftFiles.slice();
  const question = input || (files.length ? tr("请看一下我上传的材料。") : "");
  if (!question || pending || importing) return;
  const attachments = files.map(({ name, images, text }) => ({
    name,
    images,
    text,
  }));
  if (live) {
    const tag = session;
    pending = {};
    layout();
    try {
      typedQueue.push(files);
      await historyQueue;
      if (session !== tag) return;
      await control("text", question, attachments);
      if (session === tag && id("prompt").value.trim() === input) {
        id("prompt").value = "";
        clearDraft();
        layout();
      }
    } catch (err) {
      if (session === tag) {
        typedQueue = typedQueue.filter((item) => item !== files);
        errorReply(err);
      }
    }
    return;
  }
  cancelText();
  receipt = performance.now();
  const job = (textJob = ++serial);
  id("prompt").value = "";
  clearDraft();
  addUser(question, files);
  const sent = current.messages.at(-1);
  status("正在思考");
  const events = new Channel();
  events.onmessage = (e) => {
    if (textJob !== job) return;
    if (e.kind === "complete") {
      textJob = 0;
      finishTurn();
    } else {
      answerEvent(e.kind, e.data);
    }
  };
  try {
    await models.settle();
    await historyQueue;
    if (prefs.speak) await player.unlock();
    if (textJob !== job) return;
    await invoke("ask_text", {
      request: {
        id: job,
        question,
        attachments: attachments.filter((_, i) =>
          sent.attachments.some(ref => ref.id === files[i].id)),
        conversation_id: current.id,
        anchor: messageKeys.get(current.messages.at(-1)).anchor,
        speak: prefs.speak,
        options: { ...cloudOptions(prefs, settings.keys), language: uiLanguage },
      },
      events,
    });
  } catch (err) {
    if (textJob === job) {
      textJob = 0;
      errorReply(err);
    }
  }
}
function tutorEvent({ payload: e }) {
  if (!live || e.session !== session) return;
  const d = e.data;
  switch (e.kind) {
    case "fatal":
      endStudy(false);
      status(d.message);
      return;
    case "camera":
      slots.camera = { state: "on", name: d.name };
      example = false;
      renderDevices();
      return;
    case "ready":
      slots.microphone = { state: "on", name: d.name };
      renderDevices();
      status("");
      return;
    case "preview":
      if (slots.camera.state !== "on") return;
      showPreview(d.image);
      if (id("camera-empty").hidden === false) renderDevices();
      return;
    case "camera_stats":
      if (slots.camera.state === "on") id("camera-mode").textContent = d.width + " × " + d.height + " · " + Math.round(d.fps) + " fps";
      return;
    case "meter":
      id("mic-meter").value = d.level;
      composerMotion.meter(d.level);
      return;
    case "camera_error":
    case "camera_off":
    case "example":
      slots.camera = { state: d.message ? "error" : "off", error: d.message };
      example = e.kind === "example";
      showPreview(null);
      renderDevices();
      return;
    case "mic_error":
    case "mic_off":
      slots.microphone = {
        state: d.message ? "error" : "off",
        error: d.message,
      };
      id("mic-meter").value = 0;
      if (e.turn > turn) {
        turn = e.turn;
        resetTurn();
        layout();
        renderMessages();
      }
      renderDevices();
      status(d.message || "麦克风已关闭");
      return;
    case "listening":
      if (e.turn < turn) return;
      turn = e.turn;
      resetTurn();
      layout();
      renderMessages();
      typedFiles = d.wake === "text" ? typedQueue.shift() || [] : [];
      if (["zh", "en", "custom", "gesture"].includes(d.wake)) player.chime(prefs.volume);
      status(d.wake === "text" ? "正在看题" : "聆听中");
      return;
  }
  if (e.kind === "stopped") {
    if (e.turn > turn) turn = e.turn;
    return;
  }
  if (e.turn !== turn || e.turn === stoppedTurn) return;
  if (e.kind === "scene") {
    sceneFiles = [
      [d.page, tr("本轮纸面.jpg")],
      [d.roi, tr("指尖局部.jpg")],
    ]
      .filter(([url]) => url && saveCamera)
      .map(([url, name]) => ({ id: makeId(), name, images: [url], text: "", camera: true }));
    endpoint = d.endpoint_ms;
    receipt = performance.now();
    return;
  }
  if (e.kind === "transcript") {
    if (d.text) addUser(d.text, [...sceneFiles, ...typedFiles], d.anchor);
    sceneFiles = [];
    typedFiles = [];
    return;
  }
  if (e.kind === "empty") {
    errorReply("没有听清问题，可以再叫我。");
    return;
  }
  if (e.kind === "error") {
    errorReply(d.message);
    return;
  }
  if (e.kind === "complete") {
    finishTurn();
    return;
  }
  answerEvent(e.kind, d);
}
const tutorReady = Promise.all([
  listen("tutor", tutorEvent),
  invoke("stop_session"),
]);
id("stop-listening").onclick = () => {
  if (!live || statusText !== "聆听中") return;
  // Stop listening and transcribe what was said; the reply continues as usual.
  status("正在转写");
  control("finish").catch((err) => status(String(err)));
};
id("menu").onclick = openSidebar;
id("close-menu").onclick = () => closeSidebar();
id("sidebar").inert = true;
id("sidebar").addEventListener("navigation-drawer-changed", () => {
  if (!id("sidebar").opened && id("sidebar").classList.contains("is-open"))
    closeSidebar();
});
id("new-chat").onclick = () => switchChat(null);
function openSettings() {
  let origin = null;
  if (id("sidebar").opened) {
    const rect = id("profile").querySelector('[slot="end"]').getBoundingClientRect();
    origin = {x: rect.left + rect.width / 2, y: rect.top + rect.height / 2, size: rect.width};
    closeSidebar(false);
  }
  settings.open("general", origin);
}
id("profile").onclick = openSettings;
id("start-live").onclick = () =>
  tutorReady.then(beginStudy).catch((err) => status(String(err)));
id("end-live").onclick = () => endStudy();
const updates = new AppUpdates(prefs);
const models = new ModelPicker();
const usage = new ChatUsage();
models.load();
usage.load();
id("show-paper").onclick = () =>
  control("example").catch((err) => status(String(err)));
id("live-note").onclick = () =>
  control("ask").catch((err) => status(String(err)));
id("toggle-camera").onclick = () =>
  setDevice("camera", slots.camera.state !== "on");
id("toggle-mic").onclick = () =>
  setDevice("microphone", slots.microphone.state !== "on");
id("toggle-tts").onclick = toggleSpeaker;
id("toggle-gesture").onclick = () => {
  if (!live) return;
  const tag = session, enabled = !gestureWake;
  gestureWake = enabled;
  storeLocal("gestureWake", enabled);
  renderGesture();
  runInOrder(() => {
    if (session === tag) return control(enabled ? "gesture_on" : "gesture_off");
  }).catch((err) => { if (session === tag) status(String(err)); });
};
id("compose").onsubmit = (event) => {
  event.preventDefault();
  if (answering()) stopAnswer();
  else submitChat();
};
wireAttachments();
document.addEventListener("click", (event) => {
  const link = event.target.closest(".rich-text a, a[data-external]");
  if (!link) return;
  event.preventDefault();
  if (event.isTrusted)
    invoke("open_chat_link", { href: link.href }).catch((err) =>
      toast(String(err)),
    );
});
id("prompt").oninput = () => {
  layout();
};
id("prompt").onkeydown = (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229) {
    e.preventDefault();
    submitChat();
  }
};
document.querySelectorAll("[data-example]").forEach((button) => {
  button.onclick = () => startExample(button.dataset.example);
});
document.addEventListener("keydown", (e) => {
  if (id("name-dialog").open || id("ask-dialog").open) return;
  if ((e.ctrlKey || e.metaKey) && e.key === ",") {
    e.preventDefault();
    openSettings();
    return;
  }
  if (e.key === "Tab" && id("sidebar").opened) {
    const first = id("close-menu"),
      last = id("profile");
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }
});
id("sidebar").addEventListener(
  "keydown",
  (e) => {
    if (e.key !== "Escape") return;
    const menu = [...id("history").querySelectorAll("md-menu")].find(
      (item) => item.open,
    );
    if (menu) {
      e.stopPropagation();
      menu.open = false;
      menu.anchorElement.focus();
    } else closeSidebar();
  },
  true,
);
// A minimised or hidden window needs no camera preview; analysis keeps running.
document.addEventListener("visibilitychange", () => {
  if (live && session)
    control(document.hidden ? "preview_off" : "preview_on").catch(() => {});
});
window.addEventListener("pagehide", () => {
  endStudy();
  cancelText();
});
async function conversationChanged({ payload }) {
  if (payload.source === window.__TAURI__.window.getCurrentWindow().label) return;
  if (payload.action === "delete") {
    deferredRefresh.delete(payload.id);
    await historyWork(() => forgetChat(payload.id));
    return;
  }
  await refreshPeerChat(payload.id, payload.action);
}
function refreshPeerChat(chatId, action = "save") {
  return historyWork(async () => {
    await refreshHistory();
    const active = current, summary = chats.get(chatId);
    if (active.id !== chatId || !summary) return;
    active.title = summary.title;
    active.named = summary.named;
    if (action === "save") {
      // Keep the active question and its streamed answer together while a peer appends.
      if (pending) { deferredRefresh.add(chatId); return; }
      const fresh = await readChat(summary);
      if (current !== active) return;
      if (pending) { deferredRefresh.add(chatId); return; }
      // Keep object identity for streaming replies and locally pending changes.
      const local = new Map(active.messages.map(m => [messageKeys.get(m)?.id, m]));
      const dirty = chatWrites.get(active)?.dirty;
      const merged = fresh.messages.map(m => {
        const key = messageKeys.get(m), previous = local.get(key.id);
        local.delete(key.id);
        return previous && (dirty?.has(key.id) || previous === pending?.message ||
          messageKeys.get(previous).json === key.json) ? previous : m;
      });
      active.messages = merged.concat([...local.values()]);
      if (chatWrites.has(active)) chatWrites.get(active).count = active.messages.length;
      renderMessages();
    }
    layout();
  });
}
historyWork(async () => {
  await listen("conversation-changed", e => conversationChanged(e).catch(err => toast(String(err))));
  try { await importHistory(); }
  catch (err) { toast(err instanceof Error ? "对话历史导入失败，下次打开时将重试。" : String(err)); }
  await refreshHistory();
  renderHistory();
}).catch(err => toast(String(err)));
window.addEventListener("studypal-language", () => {
  const log = id("messages"),
    fromBottom = log.scrollHeight - log.scrollTop;
  applyPrefs();
  renderHistory();
  renderMessages();
  log.scrollTop = log.scrollHeight - fromBottom;
  renderDevices();
  paintDraft();
  layout();
  id("status").textContent = uiError(statusText);
});
layout();
renderHistory();
renderDevices();
