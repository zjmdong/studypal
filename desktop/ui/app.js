const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const el = (id) => document.getElementById(id);
let active = 0,
  turn = 0,
  serial = 0,
  audio,
  next = 0,
  carry = null;
let sources = new Set(),
  complete = false,
  answer,
  firstAudio = true,
  firstText,
  receipt,
  endpoint;
let timer,
  pending = false;
const status = (text) => {
  el("status").textContent = text;
};
for (const [id, fallback] of [
  ["zh", "小派"],
  ["en", "Hey Pal"],
])
  el(id).value = localStorage.getItem(id) || fallback;
function enable(on) {
  el("start").textContent = on ? "结束学习" : "开始学习";
  el("manual").disabled = true;
  el("zh").disabled = el("en").disabled = on;
}
function silence() {
  clearTimeout(timer);
  complete = false;
  carry = null;
  next = 0;
  for (const s of sources) {
    s.onended = null;
    try {
      s.stop();
    } catch {}
  }
  sources.clear();
}
function image(id, url) {
  const node = el(id);
  node.hidden = !url;
  if (url) node.src = url;
  else node.removeAttribute("src");
}
function bubble(role, text) {
  const p = document.createElement("p");
  if (role === "你") p.className = "student";
  const label = document.createElement("strong");
  label.textContent = role;
  const body = document.createElement("span");
  body.textContent = text;
  p.append(label, body);
  el("log").append(p);
  el("intro").hidden = true;
  el("log").scrollTop = el("log").scrollHeight;
  return body;
}
function sensor(action) {
  return invoke("sensor_command", { id: active, turn, action });
}
function donePlaying() {
  if (!complete || sources.size || !active) return;
  complete = false;
  const id = active,
    tag = turn;
  // Let the loudspeaker tail die before enabling hands-free follow-up.
  timer = setTimeout(async () => {
    if (id !== active || tag !== turn) return;
    await sensor("follow").catch(() => {});
    status("可以直接追问，或继续做题。");
    timer = setTimeout(() => {
      if (id === active && tag === turn) status("正在等候唤醒");
    }, 7000);
  }, 350);
}
function play(data) {
  const raw = Uint8Array.from(atob(data.data), (c) => c.charCodeAt(0));
  const bytes = new Uint8Array(raw.length + (carry === null ? 0 : 1));
  if (carry !== null) bytes[0] = carry;
  bytes.set(raw, bytes.length - raw.length);
  carry = bytes.length % 2 ? bytes[bytes.length - 1] : null;
  const n = Math.floor(bytes.length / 2);
  if (!n) return;
  const pcm = new DataView(bytes.buffer);
  const buf = audio.createBuffer(1, n, 24000);
  const floats = buf.getChannelData(0);
  for (let i = 0; i < n; i++) floats[i] = pcm.getInt16(i * 2, true) / 32768;
  const s = audio.createBufferSource();
  s.buffer = buf;
  s.connect(audio.destination);
  next = Math.max(next, audio.currentTime + 0.035);
  if (firstAudio) {
    firstAudio = false;
    const ms = Math.round(
      Math.max(data.ms, endpoint + performance.now() - receipt) +
        (next - audio.currentTime + (audio.baseLatency || 0)) * 1000,
    );
    el("timing").textContent =
      "句尾判定 " +
      endpoint +
      " ms · 首句字幕 " +
      firstText +
      " ms · 预计起声 " +
      ms +
      " ms";
    status("小派正在讲解");
  }
  sources.add(s);
  s.onended = () => {
    sources.delete(s);
    s.disconnect();
    donePlaying();
  };
  s.start(next);
  next += buf.duration;
}
function reset() {
  active = 0;
  turn = 0;
  silence();
  enable(false);
  image("live", null);
  el("waiting").hidden = false;
  el("device").textContent = "";
}
await listen("tutor", ({ payload: e }) => {
  if (e.session !== active) return;
  const d = e.data;
  if (e.kind === "fatal") {
    reset();
    status(d.message);
    return;
  }
  if (e.kind === "listening") {
    turn = e.turn;
    silence();
    answer = null;
    firstAudio = true;
    firstText = null;
    el("timing").textContent = "";
    image("page", null);
    image("roi", null);
    status("正在听你的问题…");
    return;
  }
  if (e.turn !== turn) return;
  switch (e.kind) {
    case "ready":
      el("manual").disabled = false;
      el("mic").textContent = d.name;
      status("正在等候唤醒");
      break;
    case "camera":
      el("device").textContent = d.name;
      break;
    case "camera_error":
      el("device").textContent = d.message;
      break;
    case "preview":
      image("live", d.image);
      el("waiting").hidden = true;
      el("vision").textContent = d.point
        ? "已定位指尖"
        : d.page
          ? "已找到纸面"
          : "正在找纸面";
      break;
    case "scene":
      receipt = performance.now();
      endpoint = d.endpoint_ms;
      image("page", d.page);
      image("roi", d.roi);
      break;
    case "stage":
      status(d.text);
      break;
    case "transcript":
      if (d.text) bubble("你", d.text);
      break;
    case "answer":
      if (firstText === null) firstText = d.ms;
      if (!answer) answer = bubble("小派", "");
      answer.textContent += d.text;
      el("log").scrollTop = el("log").scrollHeight;
      break;
    case "audio":
      play(d);
      break;
    case "complete":
      complete = true;
      donePlaying();
      break;
    case "empty":
      status("没有听清问题，可以再叫我。");
      break;
    case "error":
      silence();
      status(d.message);
      break;
  }
});
el("start").onclick = async () => {
  if (pending) return;
  pending = true;
  el("start").disabled = true;
  try {
    if (active) {
      reset();
      await invoke("stop_session");
      status("学习已结束");
      return;
    }
    const zh = el("zh").value.trim(),
      en = el("en").value.trim();
    if (!zh || !en) throw new Error("请填写中英文唤醒词");
    audio ||= new AudioContext();
    await audio.resume();
    active = ++serial;
    turn = 0;
    enable(true);
    status("正在打开摄像头和麦克风…");
    el("log").replaceChildren();
    el("intro").hidden = false;
    el("timing").textContent = "";
    el("mic").textContent = "";
    el("vision").textContent = "";
    image("page", null);
    image("roi", null);
    await invoke("start_session", { id: active, zh, en });
    localStorage.setItem("zh", zh);
    localStorage.setItem("en", en);
  } catch (err) {
    reset();
    status(String(err));
  } finally {
    pending = false;
    el("start").disabled = false;
  }
};
el("manual").onclick = () => sensor("ask").catch((err) => status(String(err)));
