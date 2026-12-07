"use strict";
const { invoke, Channel } = window.__TAURI__.core;
const el = id => document.getElementById(id);
const buttons = Array.from(document.querySelectorAll("nav button"));
const captions = ["透视矫正", "手部关键点与食指指尖", "指尖局部图", "纸面准星与 ROI", "停留两秒后抓拍"];
let mode = 0, rotation = null, generation = 0, saved = "";
async function select(i) {
  mode = i;
  buttons.forEach((button, index) => button.setAttribute("aria-pressed", String(index === i)));
  el("caption").textContent = captions[i];
  el("edges").disabled = i !== 0;
  el("dwell").hidden = i !== 4;
  await invoke("lab_view", {mode, rotation, edges: el("edges").checked});
}
function report(err) { el("status").textContent = String(err); }
async function start() {
  const active = ++generation;
  const events = new Channel();
  events.onmessage = data => {
    if (active !== generation) return;
    if (data.error) return report(data.error);
    el("left").src = data.left;
    el("right").hidden = !data.right;
    el("empty").hidden = !!data.right;
    if (data.right) el("right").src = data.right;
    el("dwell").value = data.progress;
    if (data.saved) saved = data.saved;
    el("status").textContent = [data.raw && "指尖 " + data.raw.map(Math.round).join(", "), data.point && "纸面 " + data.point.join(", "), saved && "已抓拍 " + saved].filter(Boolean).join("　");
  };
  await invoke("lab_start", {camera: el("camera").value, events});
}
buttons.forEach((button, i) => button.onclick = () => select(i).catch(report));
el("rotate").onclick = () => {
  rotation = rotation === null ? 0 : rotation === 270 ? null : rotation + 90;
  el("rotate").textContent = "纸面旋转：" + (rotation === null ? "自动" : rotation + "°");
  select(mode).catch(report);
};
el("edges").onchange = () => select(mode).catch(report);
el("folder").onclick = () => invoke("lab_folder").catch(report);
el("camera").onchange = () => start().catch(report);
(async () => {
  const list = await invoke("list_devices");
  el("camera").replaceChildren(...list.camera.map(name => new Option(name,name)));
  el("camera").value = list.camera.find(name=>name.includes("C920")) || list.camera[0] || "";
  await select(0); await start();
})().catch(report);
