"use strict";
// The sidebar: the main pages, projects, and the chats inside them.
let projects = [];
let drag = null; // The chat being dragged, see the end of this file.
const folded = new Set(loadLocal("foldedProjects", []));
let archiveOpen = false;
const defaultProject = () => projects.find((p) => p.is_default);
const projectById = (key) => projects.find((p) => p.id === key);
// A chat that is not saved yet belongs to the project it was started in.
const projectOf = (chat) => projectById(chat?.project_id) || defaultProject();
const projectName = (project) => (project.is_default ? tr("默认项目") : project.name);

function dayText(time) {
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const days = Math.ceil((today.getTime() - time) / 86400000);
  if (days <= 0) return tr("今天");
  if (days === 1) return tr("昨天");
  const date = new Date(time);
  const year = date.getFullYear() === today.getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString(uiLanguage === "en" ? "en-GB" : "zh-CN", { day: "numeric", month: uiLanguage === "en" ? "short" : "long", year });
}
function setFolded(key, fold) {
  if (fold) folded.add(key);
  else folded.delete(key);
  storeLocal("foldedProjects", [...folded].filter(projectById));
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
  historyWork(refreshHistory).catch((err) => toast(String(err)));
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
function dismissHistoryMenus() {
  for (const menu of document.querySelectorAll("#history md-menu")) menu.open = false;
}

function renderPlaces() {
  id("places").setAttribute("aria-label", tr("主要页面"));
  id("places").replaceChildren(...[
    [null, "chat", "对话"],
    ["memory", "bookmark", "记忆"],
    ["files", "file", "文件"],
  ].map(([name, glyph, label]) => {
    const item = el("md-list-item", {
      class: board === name && "selected",
      "data-place": name || "chat",
      "aria-current": board === name && "page",
      onclick: () => {
        openBoard(name);
        closeSidebar(false);
      },
    }, slotted(icon(glyph), "start"), tr(label));
    item.type = "button";
    return item;
  }));
}
// Chats are saved while a reply streams in. An open menu or a drag must outlive that, so the
// list is redrawn when it ends.
let historyStale = false;
function renderHistory() {
  historyStale = !!drag?.on || [...document.querySelectorAll("#history md-menu")].some((menu) => menu.open);
  if (!historyStale) drawHistory();
}
id("history").addEventListener("closed", () => {
  if (historyStale) renderHistory();
}, true);
function drawHistory() {
  renderPlaces();
  id("projects-head").replaceChildren(el("h2", { text: tr("项目") }), iconButton("plus", tr("新建项目"), () => newProject()));
  const nav = id("history"), top = nav.scrollTop;
  nav.replaceChildren();
  const shown = projects.filter((p) => !p.archived), archived = projects.filter((p) => p.archived);
  if (!chats.size && projects.length < 2) {
    nav.append(el("p", { class: "history-empty", text: tr("开始对话后，会在这里找到记录。") }));
    return;
  }
  const owned = new Map(projects.map((p) => [p.id, []]));
  for (const chat of [...chats.values()].sort((a, b) => b.updated - a.updated)) owned.get(projectOf(chat)?.id)?.push(chat);
  for (const project of shown) nav.append(projectGroup(project, owned.get(project.id)));
  if (archived.length) {
    nav.append(el("button", {
      type: "button", class: "fold-row quiet", "aria-expanded": String(archiveOpen),
      onclick: () => {
        archiveOpen = !archiveOpen;
        renderHistory();
      },
    }, icon("chevron"), icon("archive"), el("span", { class: "fold-name", text: tr("已归档的项目") }), el("span", { class: "fold-count", text: String(archived.length) })));
    if (archiveOpen)
      for (const project of archived)
        nav.append(el("div", { class: "archived-row" },
          el("span", { class: "fold-name", text: project.name }),
          textButton("text", tr("恢复"), () => setArchived(project, false))));
  }
  nav.scrollTop = top;
}
function projectGroup(project, own) {
  const open = !folded.has(project.id), name = projectName(project);
  const actions = () => [
    choice({ label: tr("在这里新建对话"), glyph: "new", run: () => switchChat(null, project.id) }),
    ...(project.is_default ? [] : [
      choice({ label: tr("重命名"), glyph: "pen", run: () => askName("重命名项目", project.name, 40, async (value) => {
        if (nameTaken(value, project)) return "已有同名项目。";
        return projectWork("project_rename", { id: project.id, name: value });
      }) }),
      choice({ label: tr("归档"), glyph: "archive", run: () => setArchived(project, true) }),
    ]),
  ];
  const group = el("section", { class: "project", "data-project": project.id, "aria-label": name },
    el("div", { class: "project-row" },
      el("button", {
        type: "button", class: "fold-row", "aria-expanded": String(open),
        onclick: () => {
          setFolded(project.id, open);
          renderHistory();
        },
      }, icon("chevron"), icon("folder"), el("span", { class: "fold-name", text: name }), el("span", { class: "fold-count", text: String(own.length) })),
      moreMenu(tr("{name}的操作", { name }), actions, "project-more")));
  if (!open) return group;
  if (!own.length) group.append(el("p", { class: "history-empty", text: tr("还没有对话，可以把对话拖到这里。") }));
  group.append(...own.map(chatRow));
  return group;
}
function chatRow(chat) {
  const title = chatTitle(chat), selected = chat.id === current.id && !board;
  const link = el("md-list-item", { class: "history-link", "aria-current": String(selected), onclick: () => switchChat(chat.id) },
    el("span", { class: "history-title", slot: "headline", text: title, title }),
    el("span", { class: "history-when", slot: "end", text: dayText(chat.updated) }));
  link.type = "button";
  const [more, menu] = moreMenu(tr("{name}的操作", { name: title }), () => [
    choice({ label: tr("重命名"), glyph: "pen", run: () => renameChat(chat) }),
    choice({ label: tr("移到别的项目…"), glyph: "move", run: () => chooseProject(chat) }),
    !projectOf(chat).is_default && choice({ label: tr("移出项目"), glyph: "out", run: () => moveChat(chat, defaultProject().id) }),
    choice({ label: tr("删除对话"), glyph: "trash", danger: true, run: () => deleteChat(chat.id) }),
  ].filter(Boolean), "history-more");
  menu.classList.add("history-actions");
  return el("div", { class: "history-item" + (selected ? " selected" : ""), "data-chat": chat.id }, link, more, menu);
}
function renameChat(chat) {
  askName("重命名对话", chatTitle(chat), 80, async (title) => {
    const updated = Date.now();
    try {
      await historyWork(() => invoke("rename_conversation", { id: chat.id, title, updated }));
    } catch {
      return "保存失败，请重试。";
    }
    const rename = { title, named: true, updated };
    Object.assign(chat, rename);
    if (chats.has(chat.id)) Object.assign(chats.get(chat.id), rename);
    if (current.id === chat.id) Object.assign(current, rename);
    renderHistory();
    layout();
  });
}

const nameTaken = (name, self) => projects.some((p) => p !== self && (p.name === name || projectName(p) === name));
// Runs one project command and redraws. Resolves to an error text, or nothing.
async function projectWork(command, args) {
  try {
    const result = await historyWork(() => invoke(command, args));
    await historyWork(refreshHistory);
    renderHistory();
    projectWork.made = result;
  } catch (err) {
    return String(err);
  }
}
// `chat`, if given, moves into the new project.
function newProject(chat) {
  askName("新建项目", "", 40, async (name) => {
    if (nameTaken(name)) return "已有同名项目。";
    const error = await projectWork("project_create", { name });
    if (!error && chat) moveChat(chat, projectWork.made);
    return error;
  });
}
async function setArchived(project, archived) {
  // An unsaved chat cannot start in an archived project.
  if (archived && current.project_id === project.id && !chats.has(current.id)) current.project_id = undefined;
  const error = await projectWork("project_archive", { id: project.id, archived });
  if (error) toast(error);
  else if (archived) toast(tr("「{name}」已归档，里面的对话还在", { name: project.name }), () => setArchived(project, false));
  else toast(tr("「{name}」已恢复", { name: project.name }));
  return !error;
}
async function moveChat(chat, target, undoing = false) {
  const from = projectOf(chat), to = projectById(target);
  if (!to || from.id === target) return;
  try {
    await historyWork(() => invoke("conversation_move", { id: chat.id, project_id: target }));
  } catch (err) {
    toast(String(err));
    return;
  }
  for (const item of [chat, chats.get(chat.id), current])
    if (item?.id === chat.id) item.project_id = target;
  setFolded(target, false);
  renderHistory();
  if (undoing) return;
  toast(to.is_default ? tr("已移出「{name}」", { name: projectName(from) }) : tr("已移到「{name}」", { name: to.name }),
    () => moveChat(chat, from.id, true));
}
function chooseProject(chat) {
  const dialog = id("move-dialog"), from = projectOf(chat);
  let target = from.id;
  const close = () => dialog.close();
  id("move-form").replaceChildren(
    el("h3", { id: "move-label", text: tr("移到哪个项目？") }),
    el("div", { class: "radio-list", role: "radiogroup", "aria-labelledby": "move-label" }, projects.filter((p) => !p.archived).map((p) =>
      el("label", {},
        el("input", { type: "radio", name: "project", checked: p === from, onchange: () => (target = p.id) }),
        icon("folder"), el("span", { text: projectName(p) }), p === from && el("small", { text: tr("现在在这里") })))),
    el("footer", {},
      textButton("text", tr("新建项目"), () => {
        close();
        newProject(chat);
      }, "plus"),
      textButton("text", tr("取消"), close),
      textButton("filled", tr("移动"), () => {
        close();
        moveChat(chat, target);
      })));
  dialog.show();
}

// Open a chat from a board, at the first message `find` accepts.
async function visitChat(chatId, find) {
  const chat = chats.get(chatId);
  if (!chat) {
    toast("这个对话已经删除了");
    return;
  }
  const project = projectOf(chat);
  if (project?.archived) {
    toast(tr("这个对话在已归档的「{name}」里", { name: project.name }), async () => {
      if (await setArchived(project, false)) visitChat(chatId, find);
    }, "恢复并打开");
    return;
  }
  await switchChat(chatId);
  const message = current.id === chatId && find && current.messages.find(find);
  if (!message) return;
  followLog = false;
  messageNodes.get(message)?.row.scrollIntoView({ block: "start" });
}

// Drag a chat onto a project. Pointer events, because the window hands file drops to the composer.
function startDrag(x, y) {
  drag.on = true;
  drag.ghost = el("div", { class: "drag-ghost" }, icon("chat"), el("span", {}, el("b", { text: chatTitle(drag.chat) }), el("small")));
  document.body.append(drag.ghost);
  id("sidebar").classList.add("dragging");
  liftRow();
  drag.tick = setInterval(() => {
    if (drag.scroll) id("history").scrollTop += drag.scroll;
  }, 16);
  dragTo(x, y);
}
const liftRow = () => document.querySelector(`[data-chat="${CSS.escape(drag.chat.id)}"]`)?.classList.add("lifted");
function dragTo(x, y) {
  drag.ghost.style.translate = `${Math.min(x + 12, innerWidth - 240)}px ${Math.min(y + 10, innerHeight - 64)}px`;
  const over = document.elementFromPoint(x, y)?.closest("[data-project]")?.dataset.project || null;
  const list = id("history").getBoundingClientRect();
  drag.scroll = y < list.top + 36 ? -9 : y > list.bottom - 36 ? 9 : 0;
  if (over !== drag.target) {
    drag.target = over;
    clearTimeout(drag.timer);
    // Waiting over a folded project opens it.
    if (over && folded.has(over))
      drag.timer = setTimeout(() => {
        setFolded(over, false);
        drawHistory();
        liftRow();
        markTarget();
      }, 600);
  }
  markTarget();
}
function markTarget() {
  const to = projectById(drag.target), ok = !!to && to !== projectOf(drag.chat);
  for (const group of document.querySelectorAll("[data-project]"))
    group.classList.toggle("drop-here", ok && group.dataset.project === to.id);
  drag.ghost.querySelector("small").textContent = !ok ? tr("拖到一个项目上")
    : to.is_default ? tr("移出项目") : tr("移到「{name}」", { name: to.name });
  drag.ghost.classList.toggle("ready", ok);
}
function endDrag(drop) {
  const done = drag;
  drag = null;
  if (!done?.on) return;
  clearTimeout(done.timer);
  clearInterval(done.tick);
  done.ghost.remove();
  id("sidebar").classList.remove("dragging");
  // The click that follows a drop must not open the chat.
  const swallow = (e) => {
    e.stopPropagation();
    e.preventDefault();
  };
  addEventListener("click", swallow, { capture: true, once: true });
  setTimeout(() => removeEventListener("click", swallow, true), 0);
  renderHistory();
  if (drop && done.target) moveChat(done.chat, done.target);
}
id("history").addEventListener("pointerdown", (e) => {
  const row = e.target.closest(".history-item");
  if (e.button || !row || e.target.closest(".history-more, md-menu")) return;
  drag = { chat: chats.get(row.dataset.chat), x: e.clientX, y: e.clientY };
});
addEventListener("pointermove", (e) => {
  if (!drag) return;
  if (!e.buttons) endDrag(false);
  else if (drag.on) dragTo(e.clientX, e.clientY);
  else if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > 5) startDrag(e.clientX, e.clientY);
});
addEventListener("pointerup", () => endDrag(true));
addEventListener("pointercancel", () => endDrag(false));
addEventListener("blur", () => endDrag(false));
addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || !drag?.on) return;
  e.stopPropagation();
  endDrag(false);
}, true);
