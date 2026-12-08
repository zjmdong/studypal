"use strict";
// Script errors go to the diagnostic log: where and what kind, with any text that
// could quote a question or an answer (anything not plain ASCII) left out.
function logScriptError(error, where = "") {
  const kind = error?.name || "Error";
  const detail = String(error?.message ?? error ?? "").replace(/[^\x20-\x7e]/g, "").slice(0, 160);
  invoke("diag_log", { module: "error", message: `${kind} ${where} ${detail}`.trim() }).catch(() => {});
}
addEventListener("error", (e) => {
  const file = (e.filename || "").split("/").pop();
  logScriptError(e.error || { message: e.message }, `${file}:${e.lineno}:${e.colno}`);
});
addEventListener("unhandledrejection", (e) => logScriptError(e.reason, "(promise)"));
window.__TAURI__.app.getVersion().then((version) => {
  id("app-version").textContent = id("update-version").textContent = version;
});
invoke("default_tutor_prompt")
  .then((prompt) => {
    window.defaultTutorPrompt = prompt;
    const app = document.createElement("script");
    app.src = "app.js";
    document.head.append(app);
  })
  .catch(() => {
    id("welcome").querySelector("p").textContent = tr(
      "初始化失败，请重新打开 StudyPal。",
    );
  });
