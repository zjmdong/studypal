"use strict";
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
