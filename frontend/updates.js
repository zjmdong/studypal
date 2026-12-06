"use strict";
class AppUpdates {
  constructor(prefs) {
    this.dialog = id("update-dialog");
    this.phase = "idle";
    this.notice = null;
    this.result = "";
    this.detail = "";
    this.ready = (async () => {
      await invoke("cancel_update"); // Release any verified package left by a reloaded WebView.
      await this.configure(prefs);
      await listen("update-progress", ({payload}) => {
        if (this.phase !== "download") return;
        this.progress = payload;
        this.paint();
      });
    })();
    this.ready.catch((err) => this.fail(err));
    id("check-update").onclick = () => this.check(false);
    id("update-now").onclick = () => this.download();
    id("update-install").onclick = () => this.install();
    id("update-later").onclick = id("update-cancel").onclick = () => this.dismiss();
    id("update-skip").onclick = () => this.skip();
    this.dialog.addEventListener("cancel", (e) => {
      e.preventDefault();
      this.dismiss();
    });
    // Release notes use the same safe Markdown renderer and link handler as chat.
    window.addEventListener("studypal-language", () => this.paint());
    setTimeout(() => this.check(true), 10000);
  }
  configure(prefs) {
    return invoke("set_update_settings", {settings: {
      automatic: prefs.updateAutomatic, source: prefs.updateSource, skipped: loadLocal("skippedUpdate", null),
    }});
  }
  async check(automatic) {
    if (this.phase !== "idle" || this.checking) return;
    this.checking = true;
    try {
      await this.ready;
      const prefs = await invoke("get_update_settings");
      if (automatic && (!prefs.automatic || Date.now() - loadLocal("updateCheckedAt", 0) < 86400000)) return;
      storeLocal("updateCheckedAt", Date.now());
      this.result = "正在检查更新";
      this.paint();
      this.notice = await invoke("check_update", {
        preferred: automatic ? null : settings.controls.updateSource.value,
      });
      this.detail = "";
      if (this.notice && !(automatic && this.notice.skipped)) {
        this.phase = "offer";
        this.result = "发现新版本 {version}";
        renderRichText(id("update-notes"), this.notice.notes);
        this.sessionChanged();
      } else {
        this.result = this.notice ? "已跳过此版本" : "已是最新版本";
      }
    } catch (err) { this.fail(err); }
    finally { this.checking = false; this.paint(); }
  }
  sessionChanged() {
    if (live) {
      if (this.dialog.open) this.dialog.close();
    } else if (this.phase !== "idle" && !this.dialog.open) {
      this.paint();
      this.dialog.show();
    }
  }
  async dismiss() {
    if (this.phase === "installing") return;
    const cancel = ["download", "verified"].includes(this.phase);
    this.phase = "idle";
    if (cancel) {
      this.result = "已取消下载";
      await invoke("cancel_update");
    }
    this.dialog.close();
    this.paint();
  }
  async skip() {
    try {
      const prefs = await invoke("skip_update_version", {version: this.notice.version});
      if (!storeLocal("skippedUpdate", prefs.skipped)) throw Error(tr("本机存储不可用，设置在本次打开期间有效。"));
      this.result = "已跳过此版本";
      await this.dismiss();
    } catch (err) { this.fail(err); }
  }
  fail(err) {
    this.result = "更新失败 · {detail}";
    this.detail = String(err).split(" · ").map(part => {
      const source = /^(\w+): (.+)$/.exec(part);
      return source ? source[1] + ": " + uiError(source[2]) : uiError(part);
    }).join(" · ");
    this.paint();
  }
  async download() {
    if (live || this.phase !== "offer") return;
    this.phase = "download";
    this.detail = "";
    this.progress = {source: this.notice.source, received: 0, total: null};
    this.paint();
    try {
      await invoke("download_and_install_update", {version: this.notice.version});
      if (this.phase === "download") this.phase = "verified";
    } catch (err) {
      if (this.phase !== "download") return;
      this.phase = "offer";
      this.fail(err);
    }
    this.paint();
  }
  async install() {
    if (live || this.phase !== "verified") return;
    this.phase = "installing";
    this.paint();
    try { await invoke("install_verified_update"); }
    catch (err) {
      await invoke("cancel_update");
      this.phase = "offer";
      this.fail(err);
    }
  }
  paint() {
    const version = this.notice?.version || "";
    id("update-result").textContent = tr(this.result, {version, detail: this.detail});
    id("check-update").disabled = this.checking || this.phase !== "idle";
    id("update-title").textContent = tr("发现新版本 {version}", {version});
    const downloading = this.phase === "download";
    const verified = ["verified", "installing"].includes(this.phase);
    const bar = id("update-progress");
    bar.hidden = !downloading;
    let status = this.detail ? tr("更新失败 · {detail}", {detail: this.detail}) : "";
    if (downloading) {
      const {source, received, total} = this.progress;
      status = tr("正在从 {source} 下载 · {size} MB", {
        source: settings.controls.updateSource.options.find(o => o.value === source)?.textContent.trim() || source,
        size: (received / 1048576).toFixed(1),
      });
      if (total) { bar.max = total; bar.value = received; }
      else bar.removeAttribute("value");
    } else if (verified) {
      status = tr(isMac ? "安装包已验证。安装后会重新打开 StudyPal。" : "安装包已验证。Windows 将请求管理员权限，安装后会重新打开 StudyPal。");
    }
    id("update-status").textContent = status;
    id("update-notes").hidden = downloading || verified;
    for (const action of ["skip", "now"]) id("update-" + action).hidden = this.phase !== "offer";
    id("update-later").hidden = downloading || this.phase === "installing";
    id("update-cancel").hidden = !downloading;
    id("update-install").hidden = !verified;
    id("update-install").disabled = this.phase === "installing";
  }
}
