"use strict";
// How much room attachments take, its limit, and cleaning up. Nothing is deleted until the
// person has seen what would go and said yes.
const storageLimits = [2, 5, 10, 20, 50];
const storageKinds = [
  ["camera", "学习时拍的", "part-history"],
  ["pdf", "PDF", "part-summary"],
  ["image", "图片", "part-memory"],
  ["text", "文本", "part-scene"],
];
function bytesText(n) {
  if (n >= 1e9) return oneDecimal(n / 1e9) + " GB";
  return n >= 1e6 ? oneDecimal(n / 1e6) + " MB" : n > 0 ? Math.max(1, Math.round(n / 1000)) + " KB" : "0 MB";
}
function usageRing(ratio) {
  const svg = svgNode("0 0 36 36", "ring" + (ratio >= 0.9 ? " high" : ""),
    `<circle cx="18" cy="18" r="15"/><circle cx="18" cy="18" r="15" pathLength="100" transform="rotate(-90 18 18)"/>`);
  svg.lastElementChild.setAttribute("stroke-dasharray", Math.min(100, ratio * 100) + " 100");
  return svg;
}
// What the backend calls a list it no longer accepts. It keeps one for ten minutes.
const planGone = (error) => String(error).startsWith("清单已失效");
const planMinutes = 10;
const storageLevels = ["ok", "near", "full"];
const storageFull = (error) => /storage_full/.test(typeof error === "string" ? error : JSON.stringify(error) || "");

class DiskSpace {
  constructor() {
    this.stats = null; // Null when the backend cannot measure storage: then nothing here is shown.
    this.draft = 0;
    this.notice = ""; // A level to tell about, once no session is running.
    this.told = "ok";
    listen("storage_state", ({ payload }) => {
      this.notice = payload.state === this.told ? "" : payload.state;
      this.load();
    });
  }
  async load() {
    const first = !this.stats;
    this.stats = await invoke("storage_stats").catch(() => null);
    document.querySelector("[data-tab=storage]").hidden = !this.stats;
    if (this.stats) {
      this.draft ||= this.stats.limit;
      // The event of startup may come before this window listens.
      if (first) this.notice ||= this.stats.state;
      if (storageLevels.indexOf(this.stats.state) < storageLevels.indexOf(this.told)) this.told = this.stats.state;
    }
    if (board === "files") paintSpace();
    if (settings.dialog.open) this.paintPage();
    this.tell();
  }
  get ratio() {
    return this.stats ? this.stats.used / this.stats.limit : 0;
  }
  get full() {
    return this.stats?.state === "full";
  }
  // A reminder never interrupts a live session.
  tell() {
    if (!this.notice || !this.stats || live) return;
    const notice = this.notice;
    this.notice = "";
    if (notice === "ok" || notice === this.told) return;
    this.told = this.stats.state;
    if (this.full) this.ask();
    else if (this.stats.state === "near")
      toast(tr("存储空间用了 {n}%", { n: Math.round(this.ratio * 100) }), () => openBoard("files"), "去清理");
  }
  // Is there room for new attachments? If not, offer to clean up.
  async room(bytes) {
    if (!this.stats) return true;
    const answer = await invoke("storage_check", { bytes }).catch(() => ({ ok: !this.full }));
    if (!answer.ok) {
      await this.load();
      this.ask(this.stats.limit, true);
    }
    return answer.ok;
  }
  // A message was stored without its attachments, because there was no room for them.
  async refused() {
    await this.load();
    toast("空间不够，附件没有存下，文字已经保存。");
    if (!live && this.stats) this.ask(this.stats.limit, true);
  }

  // Shows what would go, for the current limit or a smaller one. Resolves true once cleaned.
  // `needed`: attachments cannot be added before there is room.
  async ask(limit = this.stats.limit, needed = this.full) {
    if (this.asking) return false;
    this.asking = true;
    try {
      let done, note = "";
      while (!done) {
        const plan = await invoke("storage_plan", { limit }), shown = Date.now();
        if (!(await this.confirm(plan, limit, needed, note))) return false;
        try {
          done = await invoke("storage_clean", { token: plan.token });
        } catch (err) {
          if (!planGone(err)) throw err;
          // Nothing was deleted. Show a new list, and delete only after another yes.
          note = Date.now() - shown > (planMinutes - 0.1) * 60000 ? "清单已过期，请重新确认。" : "刚才没有清理成功，请重新确认。";
        }
      }
      toast(tr("已清理 {size}", { size: bytesText(done.bytes) }));
      await this.load();
      if (board === "files") renderBoard();
      if (chats.has(current.id)) await refreshPeerChat(current.id);
      return true;
    } catch (err) {
      toast(String(err));
      return false;
    } finally {
      this.asking = false;
    }
  }
  confirm(plan, limit, needed, note) {
    const dialog = id("clean-dialog"), smaller = limit !== this.stats.limit;
    const useful = plan.bytes > 0 && (plan.enough || !smaller);
    const names = {
      camera: ["学习时拍的画面", "最早的 {n} 张"],
      unused: ["7 天没用过的文件", "{n} 个，最久没用的先删"],
    };
    const bigger = !smaller && needed && this.stats.limit < storageLimits.at(-1) * 1e9;
    return new Promise((resolve) => {
      let chosen = false;
      const later = textButton("text", tr("以后再说"), () => dialog.close());
      later.id = "clean-later";
      later.setAttribute("autofocus", "");
      const go = useful && el("md-filled-button", { id: "clean-ok", class: "danger" }, tr("清理 {size}", { size: bytesText(plan.bytes) }));
      if (go) go.type = "submit";
      id("clean-form").replaceChildren(...[
        el("h3", { id: "clean-label", text: tr(smaller ? "新的上限放不下，要清理吗？" : needed ? "空间满了，要清理吗？" : "清理旧文件？") }),
        note && el("p", { class: "blocked again", role: "alert", text: tr(note) }),
        plan.bytes > 0
          ? el("p", { text: tr("会按下面的顺序删，腾出空间就停。") })
          : el("p", { text: tr("没有可以清理的旧文件。") }),
        plan.bytes > 0 && el("ol", { class: "clean-list" }, plan.groups.filter((g) => g.count).map((group) => {
          const [name, note] = names[group.reason] || [group.reason, "{n}"];
          return el("li", {},
            el("div", {}, el("b", { text: tr(name) }), el("small", { text: tr(note, { n: group.count.toLocaleString("en-US") }) })),
            el("span", { text: bytesText(group.bytes) }));
        })),
        plan.bytes > 0 && el("p", { text: tr("你自己发的文件，最近 7 天用过的都会留下。对话文字和记忆也不会删。删掉的文件无法恢复。") }),
        !plan.enough && el("p", { class: "blocked", text: smaller
          ? tr("清理后还有 {size}，对这个上限来说还是太满。可以先自己删一些文件，或者选大一点的上限。", { size: bytesText(plan.remaining) })
          : tr("清理后空间还是不够。可以自己再删一些文件，或者调大上限。") }),
        !smaller && needed && el("p", { class: "blocked", text: tr("不清理也不调大上限的话，就不能再添加附件。") }),
        el("footer", {}, later, bigger && textButton("text", tr("调大上限"), () => {
          dialog.close();
          settings.open("storage");
        }), go),
      ].filter(Boolean));
      id("clean-form").onsubmit = (e) => {
        e.preventDefault();
        chosen = true;
        dialog.close();
      };
      dialog.addEventListener("closed", () => resolve(chosen), { once: true });
      dialog.show();
    });
  }

  // The settings page. The new limit applies when settings are saved.
  openPage() {
    this.draft = this.stats?.limit || 0;
    this.paintPage();
    this.load();
  }
  paintPage() {
    if (!this.stats) return;
    const { used, by_kind: kinds } = this.stats, limit = this.draft, ratio = used / limit;
    const select = el("md-outlined-select", { id: "storage-limit", "aria-label": tr("最多占用"), "menu-positioning": "popover" },
      storageLimits.map((n) => materialOption(n + " GB", String(n * 1e9))));
    select.value = String(limit);
    for (const option of select.children) option.selected = option.value === select.value;
    select.onchange = () => {
      this.draft = Number(select.value);
      this.paintPage();
    };
    id("storage-page").replaceChildren(...[
      el("div", { class: "space-card" },
        el("div", { class: "space-ring" }, usageRing(ratio), el("b", { text: Math.round(ratio * 100) + "%" })),
        el("div", { class: "space-detail" },
          el("p", {}, el("b", { text: bytesText(used) }), " / " + bytesText(limit)),
          el("ul", {}, storageKinds.map(([key, name, css]) =>
            el("li", {}, el("i", { class: "swatch " + css }), el("span", { text: tr(name) }), el("span", { text: bytesText(kinds[key] || 0) })))))),
      el("label", { class: "setting" }, el("span", { text: tr("最多占用") }), select),
      used > limit && el("p", { class: "cut-note", role: "status" }, icon("alert"),
        tr("现在用了 {size}，这个上限放不下。保存时会列出要清理什么，你确认后才会删。", { size: bytesText(used) })),
      el("p", { class: "field-note", text: tr("用到 90% 会提醒你。满了会请你确认清理：先删学习时拍的画面，再删 7 天没用过的文件。不清理就不能再添加附件，也可以调大上限。对话文字和记忆不会删。") }),
    ].filter(Boolean));
  }
  // False keeps the settings open: the person chose not to clean up.
  async saveLimit() {
    const limit = this.draft;
    if (!this.stats || !limit || limit === this.stats.limit) return true;
    if (this.stats.used > limit && !(await this.ask(limit))) return false;
    await invoke("set_storage_limit", { bytes: limit });
    await this.load();
    return true;
  }
}
