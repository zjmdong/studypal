"use strict";
// The memory and file boards. They cover the chat; a live session goes on underneath.
let board = null;
let boardVisit = 0; // Late answers for a board that was left or redrawn are dropped.
function openBoard(name) {
  if (board === name && !name) return;
  board = name;
  memoryBoard.editing = null;
  memoryBoard.moving = true;
  renderBoard();
  layout();
  if (name) id("board").focus();
  else {
    // Formulas cannot be measured while the chat is covered.
    renderMessages();
    requestAnimationFrame(() => fitFormulas(id("messages")));
  }
}
function renderBoard() {
  boardVisit++;
  if (board === "memory") memoryBoard.open();
  else if (board === "files") fileBoard.open();
  else id("board").replaceChildren();
}
function boardHead(title, note, ...right) {
  return el("header", { class: "board-head" },
    iconButton("back", tr("回到对话"), () => openBoard(null), "board-back"),
    el("div", { class: "board-title" }, el("h1", { text: tr(title) }), el("p", { text: tr(note) })),
    el("button", { type: "button", class: "live-chip", onclick: () => openBoard(null) }, el("i"), tr("实时学习进行中")),
    ...right);
}
function searchBox(state, label, search) {
  const input = el("input", { type: "search", placeholder: tr(label), "aria-label": tr(label) });
  input.value = state.query;
  let timer;
  input.oninput = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      state.query = input.value.trim();
      search();
    }, 200);
  };
  return el("label", { class: "search" }, icon("search"), input);
}
function projectFilter(state, search) {
  if (state.project && !projectById(state.project)) state.project = "";
  const button = el("button", { type: "button", class: "pick outlined" }), menu = el("md-menu");
  const paint = () => button.replaceChildren(icon("folder"),
    el("span", { class: "pick-text", text: state.project ? projectName(projectById(state.project)) : tr("全部项目") }), icon("down"));
  const option = (key, label, note) => choice({ label, note, selected: state.project === key, run: () => {
    state.project = key;
    paint();
    search();
  } });
  menuOn(button, menu, () => [option("", tr("全部项目")),
    ...projects.map((p) => option(p.id, projectName(p), p.archived && tr("已归档")))]);
  paint();
  return el("span", { class: "pick-wrap" }, button, menu);
}
const emptyState = (glyph, title, note, ...more) => el("div", { class: "empty" },
  el("span", { class: "empty-mark" }, icon(glyph)), el("h2", { text: tr(title) }), el("p", { text: tr(note) }), ...more);
// Run `work` the first time `node` comes near the visible part of its list.
const seen = new IntersectionObserver((entries) => {
  for (const entry of entries)
    if (entry.isIntersecting) {
      seen.unobserve(entry.target);
      entry.target.onseen();
    }
}, { rootMargin: "300px" });
function whenSeen(node, work) {
  node.onseen = work;
  seen.observe(node);
  return node;
}
const fromChat = (chat) => tr("来自「{name}」", { name: chatTitle(chat) });
const chatLink = (label, title, onclick) => el("button", { type: "button", class: "link", title, onclick }, icon("jump"), el("span", { text: label }));

/* Memory */
const memoryTypes = [
  ["weakness", "容易卡住的地方"],
  ["strength", "已经掌握的"],
  ["preference", "喜欢的学习方式"],
  ["habit", "学习习惯"],
  ["goal", "目标"],
  ["profile", "基本情况"],
  ["event", "最近的事"],
  ["note", "其他"],
];
const memoryBoard = {
  query: "", project: "", editing: null, notes: [], on: true, stats: null, points: [], model: null,
  async open() {
    const visit = boardVisit;
    const missing = () => null;
    try {
      const [notes, on, stats, points, model] = await Promise.all([
        invoke("memory_list", {}), invoke("memory_enabled"),
        invoke("memory_stats").catch(missing), invoke("memory_points").catch(missing),
        invoke("memory_model_state").catch(missing),
      ]);
      if (visit !== boardVisit) return;
      Object.assign(this, { notes, on, stats, points: points?.points || [], model });
    } catch (err) {
      if (visit !== boardVisit) return;
      toast(String(err));
    }
    this.paint();
  },
  paint() {
    const { notes, on } = this, top = this.scroller?.isConnected ? this.scroller.scrollTop : 0;
    const toggle = el("md-switch", { "aria-label": tr("使用记忆") });
    toggle.selected = on;
    toggle.addEventListener("change", () => this.change("set_memory_enabled", { enabled: toggle.selected }));
    const search = () => this.search();
    const save = (format) => async () => {
      try {
        toast(tr("已保存到“下载”文件夹：{name}", { name: await invoke("memory_save", { format }) }));
      } catch (err) {
        toast(String(err));
      }
    };
    const none = !notes.length;
    const menu = moreMenu(tr("更多"), () => [
      choice({ label: tr("导出为 Markdown"), note: tr("方便阅读和打印"), glyph: "download", disabled: none, run: save("markdown") }),
      choice({ label: tr("导出为 JSON"), note: tr("方便给别的软件用"), glyph: "download", disabled: none, run: save("json") }),
      el("md-divider", { role: "separator", tabindex: "-1" }),
      choice({ label: tr("清空全部记忆…"), glyph: "trash", danger: true, disabled: none, run: () => this.clear() }),
    ], "board-more");
    this.list = el("div", { id: "memory-list", class: !on && "off" });
    this.cards = el("div", { class: "memory-cards" });
    this.scroller = el("div", { class: "board-list" }, this.cards,
      !none && el("div", { class: "board-tools stuck" }, searchBox(this, "搜索记忆", search), projectFilter(this, search)), this.list);
    id("board").replaceChildren(
      boardHead("记忆", "小派从对话里记下的、关于你的事。以后讲题时会用到。",
        el("label", { class: "switch-line" }, el("span", { text: tr(on ? "已开启" : "已关闭") }), toggle), ...menu),
      ...(on ? [] : [el("div", { class: "notice", role: "status" }, icon("info"),
        el("p", { text: none ? tr("记忆已关闭，小派不会记新的内容。")
          : tr("记忆已关闭。这 {n} 条都还在，但小派不会用它们，也不会记新的。", { n: notes.length }) }))]),
      this.scroller);
    this.paintCards();
    this.search();
    this.scroller.scrollTop = top;
  },
  // The model that finds memories by meaning is downloaded once, in the background.
  modelEvent(model) {
    const ready = model.state === "ready" && this.model?.state !== "ready";
    this.model = model;
    if (board !== "memory") return;
    paintModel(model, this.on);
    if (ready) setTimeout(() => this.recount(), 2000); // Older memories get their vectors first.
  },
  async recount() {
    const [stats, points] = await Promise.all([invoke("memory_stats"), invoke("memory_points")]).catch(() => []);
    if (!stats || board !== "memory") return;
    Object.assign(this, { stats, points: points.points });
    this.paintCards();
  },
  paintCards() {
    this.cards.replaceChildren(growthCard(this.notes, this.stats, this.moving), engineCard(this.stats, this.points, this.on, this.moving));
    paintModel(this.model, this.on);
    this.moving = false;
  },
  async search() {
    const { query, project, notes } = this, ticket = (this.ticket = (this.ticket || 0) + 1);
    let found = project ? notes.filter((n) => n.scope === "project:" + project) : notes;
    if (query) {
      try {
        found = await invoke("memory_list", { query, project_id: project || null });
      } catch (err) {
        toast(String(err));
        return;
      }
      if (ticket !== this.ticket) return;
    }
    this.paintList(found);
  },
  paintList(found) {
    this.found = found;
    if (!this.notes.length) {
      this.list.replaceChildren(emptyState("bookmark", "还没有记忆", "多聊几次，小派会记下你容易卡住的地方和喜欢的学习方式。你也可以直接告诉它：",
        el("blockquote", { text: tr("记住，我喜欢先看图再看公式。") })));
      return;
    }
    if (!found.length) {
      this.list.replaceChildren(emptyState("search", "没有找到相关的记忆", "换个词试试，或者选「全部项目」。"));
      return;
    }
    const known = new Set(memoryTypes.map(([key]) => key));
    const groups = [["置顶", found.filter((n) => n.pinned), "讲题时一定会用到"],
      ...memoryTypes.map(([key, name]) => [name, found.filter((n) => !n.pinned && (n.type === key || (key === "note" && !known.has(n.type))))])];
    this.list.replaceChildren(...groups.filter(([, items]) => items.length).map(([name, items, note]) =>
      el("section", { class: "memory-group" },
        el("h2", {}, tr(name), note && el("small", { text: tr(note) })),
        el("ul", {}, items.map((n) => (this.editing === n.id ? this.editor(n) : this.row(n)))))));
  },
  row(note) {
    const project = note.scope?.startsWith("project:") && projectById(note.scope.slice(8));
    const source = el("span", { class: "source" });
    const name = memoryTypes.find(([key]) => key === note.type)?.[1];
    return el("li", { class: "memory", "data-memory": note.id },
      el("div", { class: "memory-main" }, el("p", { text: note.text }),
        el("div", { class: "memory-meta" }, whenSeen(source, () => this.showSource(note, source)),
          project && el("span", {}, icon("folder"), projectName(project)),
          note.pinned && name && el("span", { text: tr(name) }), el("span", { text: dayText(note.created_at) }))),
      el("div", { class: "memory-actions" },
        iconButton("pin", tr(note.pinned ? "取消置顶" : "置顶"), () => this.change("memory_pin", { id: note.id, pinned: !note.pinned }), note.pinned ? "pinned" : ""),
        iconButton("pen", tr("修改"), () => {
          this.editing = note.id;
          this.paintList(this.found);
        }),
        iconButton("trash", tr("删除"), () => this.remove(note))));
  },
  async showSource(note, node) {
    let rows;
    try {
      rows = await invoke("memory_sources", { id: note.id });
    } catch {
      return;
    }
    // One entry per chat, at its latest turn.
    const turns = new Map(rows.filter((r) => chats.has(r.conversation_id)).map((r) => [r.conversation_id, r.anchor]));
    const visit = (key) => visitChat(key, (m) => messageKeys.get(m)?.anchor === turns.get(key));
    const list = [...turns.keys()].map((key) => chats.get(key));
    if (!list.length) node.textContent = tr("来源对话已删除");
    else if (list.length === 1) node.replaceChildren(chatLink(fromChat(list[0]), chatTitle(list[0]), () => visit(list[0].id)));
    else {
      const link = chatLink(tr("来自 {n} 个对话", { n: list.length }), ""), menu = el("md-menu");
      menuOn(link, menu, () => list.map((c) => choice({ label: chatTitle(c), note: dayText(c.updated), run: () => visit(c.id) })));
      node.replaceChildren(link, menu);
    }
  },
  editor(note) {
    const limit = 120, field = el("textarea", { rows: 2, maxlength: limit, "aria-label": tr("修改这条记忆") }), left = el("small");
    field.value = note.text;
    const count = () => (left.textContent = `${field.value.length} / ${limit}`);
    const done = () => {
      this.editing = null;
      this.paintList(this.found);
    };
    const save = async () => {
      const text = field.value.trim();
      if (!text) field.focus();
      else if (text === note.text) done();
      else if (await this.change("memory_update", { id: note.id, text }, false)) {
        this.editing = null;
        this.open();
      }
    };
    field.oninput = count;
    field.onkeydown = (e) => {
      if (e.key === "Escape") done();
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        save();
      }
    };
    count();
    requestAnimationFrame(() => field.focus());
    return el("li", { class: "memory editing" }, field,
      el("div", { class: "edit-foot" }, left, textButton("text", tr("取消"), done), textButton("filled-tonal", tr("保存"), save)));
  },
  // Run a command, then show what is stored now, also after a failure.
  async change(command, args, reload = true) {
    let ok = true;
    try {
      await invoke(command, args);
    } catch (err) {
      ok = false;
      toast(String(err));
    }
    if (reload && board === "memory") await this.open();
    return ok;
  },
  async remove(note) {
    if (await askChoice("删除这条记忆？", tr("“{text}”删除后无法恢复，小派也不会再自动记下它。", { text: note.text }), "删除", "取消", true))
      await this.change("memory_delete", { id: note.id });
  },
  async clear() {
    if (await askChoice(tr("清空全部 {n} 条记忆？", { n: this.notes.length }),
      "清空后无法恢复，对话和文件不受影响。想留一份的话，先导出再清空。", "全部清空", "取消", true))
      await this.change("memory_clear");
  },
};

/* Files */
const fileKinds = [["", "全部"], ["image", "图片"], ["pdf", "PDF"], ["text", "文本"], ["camera", "学习时拍的"]];
// The newest items of several paged sources, in one order.
class NewestFirst {
  constructor(sources) {
    this.sources = sources.map((read) => ({ read, rows: [], offset: 0, done: false }));
  }
  get done() {
    return this.sources.every((s) => s.done && !s.rows.length);
  }
  async next(count) {
    const result = [], page = 40;
    while (result.length < count && !this.done) {
      await Promise.all(this.sources.filter((s) => !s.done && !s.rows.length).map(async (s) => {
        const rows = await s.read(s.offset, page);
        s.offset += rows.length;
        s.done = rows.length < page;
        s.rows = rows;
      }));
      const ready = this.sources.filter((s) => s.rows.length);
      if (!ready.length) continue;
      result.push(ready.reduce((a, b) => (b.rows[0].at > a.rows[0].at ? b : a)).rows.shift());
    }
    return result;
  }
}
const fileBoard = {
  query: "", project: "", kind: "",
  open() {
    const list = () => this.load(), marks = space.stats ? fileKinds : fileKinds.slice(0, -1);
    const tabs = el("div", { class: "kinds", role: "group", "aria-label": tr("按类型筛选") }, marks.map(([key, name]) =>
      el("button", { type: "button", "data-kind": key, "aria-pressed": String(this.kind === key), text: tr(name), onclick: (e) => {
        this.kind = key;
        for (const tab of tabs.children) tab.setAttribute("aria-pressed", String(tab === e.currentTarget));
        this.load();
      } })));
    this.list = el("div", { class: "board-list", id: "file-list" });
    this.tools = el("div", { hidden: true }, el("div", { class: "board-tools" }, searchBox(this, "搜索文件名", list), projectFilter(this, list)), tabs);
    id("board").replaceChildren(
      boardHead("文件", space.stats ? "对话里的图片、PDF、文本和学习时拍的画面，都在这里。" : "对话里的图片、PDF 和文本，都在这里。", el("span", { id: "space-meter" })),
      el("div", { id: "space-note" }), this.tools, this.list);
    paintSpace();
    space.load();
    return this.load();
  },
  filters() {
    return { query: this.query || null, project_id: this.project || null };
  },
  async load() {
    const visit = boardVisit, ticket = (this.ticket = (this.ticket || 0) + 1), { kind } = this;
    const files = (more) => (offset, limit) => invoke("list_files", { ...this.filters(), ...more, offset, limit })
      .then((rows) => rows.map((f) => ({ ...f, at: f.created_at })));
    const sessions = (offset, limit) => invoke("camera_sessions", { ...this.filters(), offset, limit })
      .then((rows) => rows.map((s) => ({ ...s, kind: "camera", at: s.latest_at })));
    const sources = [];
    // A chat's desk photos are one card. An older backend cannot tell them from other images.
    if (kind !== "camera") sources.push(files({ kind: kind || null, ...(space.stats && { origin: "upload" }) }));
    if (space.stats && (!kind || kind === "camera")) sources.push(sessions);
    const pages = new NewestFirst(sources), grid = el("ul", { class: "file-grid" });
    const more = async () => {
      let rows;
      try {
        rows = await pages.next(40);
      } catch (err) {
        if (visit === boardVisit) toast(String(err));
        return;
      }
      if (visit !== boardVisit || ticket !== this.ticket) return;
      grid.append(...rows.map((f) => this.card(f)));
      if (!grid.isConnected) this.show(grid);
      if (!pages.done) whenSeen(grid.lastElementChild, more);
    };
    await more();
  },
  show(grid) {
    const narrowed = this.query || this.project || this.kind;
    if (grid.childElementCount || narrowed) this.tools.hidden = false;
    this.list.replaceChildren(grid.childElementCount ? grid
      : narrowed ? emptyState("search", "没有找到文件", "换个名字试试，或者放宽筛选条件。")
      : emptyState("file", "还没有文件", "在对话里点输入框左边的 ＋，添加图片、PDF 或文本，之后都能在这里找到。",
        textButton("filled-tonal", tr("去对话里添加"), () => openBoard(null))));
  },
  card(f) {
    const camera = f.kind === "camera", name = camera ? tr("学习时拍的画面") : f.name;
    const thumb = el("button", { type: "button", class: "file-thumb", "data-kind": f.kind, "aria-label": tr("打开 {name}", { name }), onclick: () => this.view(f, name) },
      f.kind === "pdf" && el("span", { class: "badge", text: "PDF" }),
      camera && el("span", { class: "badge", text: tr("{n} 张", { n: f.count }) }));
    whenSeen(thumb, () => this.preview(f, thumb));
    const chat = chats.get(f.conversation_id), visit = () => visitChat(f.conversation_id, (m) => m.attachments?.some((a) => (camera ? a.camera : a.name === f.name)));
    return el("li", { class: "file-card", "data-file": f.id || f.conversation_id }, thumb,
      el("div", { class: "file-row" }, el("b", { text: name, title: name }), moreMenu(tr("{name}的操作", { name }), () => [
        choice({ label: tr("打开"), glyph: "eye", run: () => this.view(f, name) }),
        choice({ label: tr("跳到对话"), glyph: "jump", disabled: !chat, run: visit }),
        choice({ label: tr("删除"), glyph: "trash", danger: true, run: () => this.remove(f, name) }),
      ], "file-more")),
      el("p", { text: [Number.isFinite(f.size) && bytesText(f.size), f.pages && tr("{n} 页", { n: f.pages }), dayText(f.at)].filter(Boolean).join(" · ") }),
      chat && chatLink(fromChat(chat), chatTitle(chat), visit));
  },
  async preview(f, thumb) {
    try {
      if (f.kind === "text") {
        const { text } = await invoke("open_file", { id: f.id, preview: true });
        thumb.prepend(el("pre", { text: text.slice(0, 400) }));
        return;
      }
      const url = await invoke("file_thumbnail", { id: f.cover_id || f.id });
      if (url) thumb.prepend(el("img", { src: url, alt: "" }));
    } catch {
      thumb.prepend(icon(f.kind === "camera" ? "image" : f.kind === "image" ? "image" : "file"));
    }
  },
  async view(f, name) {
    try {
      if (f.kind === "pdf") await this.viewPdf(f);
      else if (f.kind === "camera") await this.viewPhotos(f, name);
      else viewFile(await invoke("open_file", { id: f.id }));
    } catch (err) {
      toast(String(err));
    }
  },
  // PDFs of older versions were kept only as pictures of their pages: those open here.
  async viewPdf(f) {
    try {
      await invoke("open_in_system", { id: f.id });
    } catch (err) {
      const file = await invoke("open_file", { id: f.id }).catch(() => null);
      if (!file?.images?.length) throw err;
      viewFile(file);
    }
  },
  // Every desk photo of one chat. The filter is checked here too: these rows may be deleted.
  async photos(chatId) {
    const result = [], limit = 100;
    for (let offset = 0; ; offset += limit) {
      const rows = await invoke("list_files", { origin: "camera", conversation_id: chatId, offset, limit });
      result.push(...rows.filter((f) => f.origin === "camera" && f.conversation_id === chatId));
      if (rows.length < limit) return result;
    }
  },
  async viewPhotos(f, name) {
    const photos = await this.photos(f.conversation_id);
    viewFile({ name: tr("{name}（{n} 张）", { name, n: photos.length }), images: [], text: "" });
    id("file-content").append(el("div", { class: "shots" }, photos.map((photo) => {
      const shot = el("button", { type: "button", "aria-label": tr("放大 {name}", { name: photo.name }), "aria-pressed": "false" });
      const image = el("img", { alt: "" });
      shot.onclick = async () => {
        const large = shot.getAttribute("aria-pressed") !== "true";
        shot.setAttribute("aria-pressed", String(large));
        if (!large || shot.full) return;
        shot.full = true;
        const { images } = await invoke("open_file", { id: photo.id }).catch(() => ({ images: [] }));
        if (images[0]) image.src = images[0];
      };
      return whenSeen(shot, async () => {
        const url = await invoke("file_thumbnail", { id: photo.id }).catch(() => "");
        if (!url) return;
        image.src ||= url;
        shot.append(image);
      });
    })));
  },
  async remove(f, name) {
    const camera = f.kind === "camera";
    if (!(await askChoice(camera ? tr("删除这 {n} 张照片？", { n: f.count }) : tr("删除「{name}」？", { name }),
      "删除后无法恢复。对话还在，原来的位置会显示「附件已删除」，小派以后也读不到它。", "删除", "取消", true))) return;
    try {
      if (camera) await invoke("delete_files", { ids: (await this.photos(f.conversation_id)).map((p) => p.id) });
      else await invoke("delete_file", { id: f.id });
    } catch (err) {
      toast(String(err));
    }
    if (f.conversation_id === current.id) refreshPeerChat(current.id).catch((err) => toast(String(err)));
    if (board === "files") {
      await space.load();
      await this.load();
    }
  },
};
// The ring at the top of the file board, and a note when space runs out.
function paintSpace() {
  const meter = id("space-meter"), note = id("space-note");
  if (!meter) return;
  const { stats, ratio } = space;
  meter.replaceChildren();
  note.replaceChildren();
  if (!stats) return;
  const open = () => settings.open("storage");
  const label = tr("已用 {used}，共 {limit}。打开存储设置", { used: bytesText(stats.used), limit: bytesText(stats.limit) });
  meter.append(el("button", { type: "button", class: "space-meter", "aria-label": label, title: label, onclick: open },
    usageRing(ratio), el("span", {}, el("b", { text: Math.round(ratio * 100) + "%" }),
      el("small", { text: bytesText(stats.used) + " / " + bytesText(stats.limit) }))));
  if (stats.state === "ok") return;
  note.append(el("div", { class: "notice", role: "status" }, icon("info"),
    el("p", { text: tr(space.full ? "空间满了，现在不能添加附件。清理旧文件或调大上限后就能继续。" : "空间快满了。可以自己删掉不用的文件，也可以一次清理旧文件。") }),
    space.full && textButton("text", tr("调大上限"), open), textButton("text", tr("清理旧文件"), () => space.ask())));
}
