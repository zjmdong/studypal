import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { handoutPDF } from "./steps.mjs";

// Answers that need gigabytes of files, weeks of use or a model: storage, memories and their
// statistics. Everything else goes to the real commands and an isolated database.
function fakeBackend() {
  const day = 86400000, now = Date.now(), GB = 1e9;
  const fake = (window.fake = {
    calls: [], on: true, storage: false, state: { limit: 10 * GB, camera: 1.92 * GB, pdf: 0.86 * GB, image: 0.41 * GB, text: 0.01 * GB, stale: 0.34 * GB },
    notes: [
      ["m1", "weakness", "分式约分前常忘记先因式分解。", 3, true], ["m2", "weakness", "求闭区间最值时，会漏掉端点。", 1],
      ["m3", "preference", "喜欢先看图，再看公式。", 4], ["m4", "goal", "期末数学想考到 120 分以上。", 12], ["m5", "event", "12 月 20 日有物理月考。", 20],
    ].map(([id, type, text, age, pinned]) => ({ id, type, text, pinned: !!pinned, scope: "global", created_at: now - age * day })),
  });
  const s = fake.state, used = () => s.camera + s.pdf + s.image + s.text;
  const level = () => (used() >= s.limit ? "full" : used() >= s.limit * 0.9 ? "near" : "ok");
  const commands = {
    memory_list: ({ query, project_id }) => fake.notes.filter((n) => (!query || n.text.includes(query)) && (!project_id || n.scope === "project:" + project_id))
      .sort((a, b) => b.pinned - a.pinned || b.created_at - a.created_at),
    memory_enabled: () => fake.on,
    set_memory_enabled: ({ enabled }) => void (fake.on = enabled),
    memory_pin: ({ id, pinned }) => void (fake.notes.find((n) => n.id === id).pinned = pinned),
    memory_update: ({ id, text }) => void (fake.notes.find((n) => n.id === id).text = text),
    memory_delete: ({ id }) => void (fake.notes = fake.notes.filter((n) => n.id !== id)),
    memory_clear: () => void (fake.notes = []),
    memory_sources: ({ id }) => fake.sources?.[id] || [],
    memory_save: ({ format }) => "StudyPal-memory-test." + format,
    memory_stats: () => fake.storage ? { items: fake.notes.length, conversations: 3, week: 3, growth: Array.from({ length: 30 }, (_, i) => Math.round(i / 6)), vectors: 309, today: 9, search_ms: 4, db_bytes: 18.6e6 } : undefined,
    memory_points: () => fake.storage ? { points: Array.from({ length: 300 }, (_, i) => [Math.sin(i * 1.7) * 0.8, Math.cos(i * 2.3) * 0.7, Math.sin(i * 0.9) * 0.6, i > 290]) } : undefined,
    storage_stats: () => fake.storage ? { limit: s.limit, used: used(), by_kind: { camera: s.camera, pdf: s.pdf, image: s.image, text: s.text }, state: level() } : undefined,
    set_storage_limit: ({ bytes }) => void (s.limit = bytes),
    storage_check: ({ bytes }) => ({ ok: used() + bytes < s.limit, used: used(), limit: s.limit }),
    memory_model_state: () => fake.model || { state: "ready", received: 135, total: 135 },
    storage_plan: ({ limit }) => {
      const need = Math.max(0, used() - limit * 0.8), camera = Math.min(s.camera, need), unused = Math.min(s.stale, need - camera);
      fake.plan = { camera, unused };
      fake.plans = (fake.plans || 0) + 1;
      return { token: "one-time", bytes: camera + unused, remaining: used() - camera - unused, enough: camera + unused >= need,
        groups: [{ reason: "camera", count: Math.round(camera / 3e5), bytes: camera }, { reason: "unused", count: unused ? 3 : 0, bytes: unused }] };
    },
    storage_clean: () => { s.camera -= fake.plan.camera; s.pdf -= fake.plan.unused; s.stale -= fake.plan.unused; return { count: 1, bytes: fake.plan.camera + fake.plan.unused }; },
    camera_sessions: ({ offset, project_id }) => offset || project_id || !fake.photos ? [] : [{ conversation_id: fake.photos.chat, conversation_title: "", count: fake.photos.ids.length, size: 900000, latest_at: now - 1000, cover_id: fake.photos.ids[0] }],
    delete_files: ({ ids }) => void (fake.deleted = ids),
  };
  const real = window.fetch;
  window.fetch = async (url, options) => {
    const command = /ipc(?:\.localhost)?\/+([a-z_]+)$/.exec(decodeURIComponent(String(url?.url || url)))?.[1];
    const args = () => JSON.parse(typeof options.body === "string" ? options.body : new TextDecoder().decode(options.body));
    const reply = (body, kind = "ok") => new Response(JSON.stringify(body ?? null), { headers: { "Content-Type": "application/json", "Tauri-Response": kind } });
    if (command && fake.fail?.[command]) return reply(fake.fail[command], "error");
    if (command && commands[command]) {
      const data = args(), answer = commands[command](data);
      fake.calls.push([command, data]);
      const missing = answer === undefined && /^(storage_stats|memory_stats|memory_points)$/.test(command);
      return missing ? reply("Command not found", "error") : reply(answer);
    }
    if (command === "list_files" && fake.photos) {
      const data = args();
      const rows = await (await real(url, { ...options, body: JSON.stringify({ ...data, limit: 100 }) })).json();
      const marked = rows.map((f) => ({ ...f, origin: fake.photos.ids.includes(f.id) ? "camera" : "upload" }));
      return reply(marked.filter((f) => !data.origin || f.origin === data.origin));
    }
    return real(url, options);
  };
}

export async function boardChecks(evaluate, until, cdp, screenshot) {
  const wait = (expression, label) => until(() => evaluate(`!!(${expression})`), 12000, label || expression);
  const size = (width, height) => cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  const center = (expression) => evaluate(`(() => { const r=(${expression}).getBoundingClientRect(); return [r.left+Math.min(r.width/2,90), r.top+r.height/2]; })()`);
  const mouse = (type, [x, y], buttons = 0) => cdp("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });
  const key = async (name, code) => {
    for (const type of ["keyDown", "keyUp"]) await cdp("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code });
  };
  // Text wider than its box, and buttons off the page.
  const overflow = () => evaluate(`[...document.querySelectorAll(".board *, #sidebar.is-open .drawer-sheet *, md-dialog[open] form *")].filter((n) => {
    const r = n.getBoundingClientRect(), css = getComputedStyle(n);
    return r.width && !n.closest("canvas,svg,md-icon-button,md-switch") && (r.right > innerWidth + 1 || r.left < -1 || (!n.childElementCount && n.scrollWidth > n.clientWidth + 2 && css.overflowX === "visible" && css.display !== "inline" && n.clientWidth));
  }).map((n) => n.tagName + "." + n.className + ":" + n.textContent.slice(0, 24))`);

  await cdp("Page.enable");
  await cdp("Page.addScriptToEvaluateOnNewDocument", { source: `(${fakeBackend})()` });
  await evaluate("localStorage.clear(); localStorage.setItem('studypal.desktop.history.sqlite','1'); location.reload()");
  await delay(500);
  await wait("typeof space==='object' && !!id('profile').onclick && projects.length>0");
  await size(1180, 780);
  // The backend really starts its download here. Only the replayed events count.
  await evaluate("window.modelEvent=memoryBoard.modelEvent.bind(memoryBoard); memoryBoard.modelEvent=()=>{}; true");

  // Projects and chats, made the way the app makes them.
  const ids = await evaluate(`(async () => {
    const maths = await invoke("project_create", { name: "高二数学" }), physics = await invoke("project_create", { name: "高二物理" });
    await refreshHistory();
    const image = (color) => { const c = document.createElement("canvas"); c.width = 320; c.height = 240; const p = c.getContext("2d"); p.fillStyle = color; p.fillRect(0, 0, 320, 240); p.fillStyle = "#222"; p.font = "40px sans-serif"; p.fillText("y = x² − 2x", 30, 130); return c.toDataURL("image/jpeg", 0.8); };
    const chats = {};
    const make = async (name, project, title, files = []) => {
      const chat = makeChat(project);
      Object.assign(chat, { title, named: true });
      const user = { role: "user", text: title, attachments: files.map(({ id, name, camera }) => ({ id, name, camera: !!camera })) };
      for (const file of files) fileMemory.set(file.id, { ...file, chat: chat.id });
      chat.messages.push(user, { role: "assistant", text: "先看第一步。", timing: {} });
      await saveChat(chat, false);
      chats[name] = chat.id;
    };
    await make("plain", undefined, "纸上学习笔记");
    await make("interval", maths, "二次函数在闭区间上的最值", [{ id: makeId(), name: "笔记.txt", images: [], text: "闭区间要比较端点。\\n开口向上时看顶点。" }, { id: makeId(), name: "抛物线.jpg", images: [image("#f3efe4")], text: "" }]);
    await make("slope", physics, "速度时间图怎么求路程", [{ id: makeId(), name: "本轮纸面.jpg", images: [image("#e9eef5")], text: "", camera: true }, { id: makeId(), name: "指尖局部.jpg", images: [image("#dfe9df")], text: "", camera: true }]);
    await refreshHistory();
    return { maths, physics, ...chats };
  })()`);
  const projectOf = (chat) => evaluate(`chats.get(${JSON.stringify(chat)}).project_id`);
  const row = (chat) => `document.querySelector('[data-chat="${chat}"]')`;
  const group = (project) => `document.querySelector('[data-project="${project}"] .project-row')`;

  // Sidebar: grouped by project, folding, and a project made in place.
  await evaluate("id('menu').click()");
  await wait("id('sidebar').opened");
  await delay(400);
  assert.equal(await evaluate("document.querySelectorAll('.project').length"), 3);
  assert.equal(await evaluate(`document.querySelectorAll('[data-project="${ids.maths}"] .history-item').length`), 1);
  await screenshot("sidebar");
  assert.deepEqual(await overflow(), []);
  await evaluate(`${group(ids.maths)}.querySelector(".fold-row").click()`);
  assert.equal(await evaluate(`document.querySelectorAll('[data-project="${ids.maths}"] .history-item').length`), 0);
  const ask = async (value) => {
    await wait("id('name-dialog').open");
    await evaluate(`id('name-value').value=${JSON.stringify(value)}; id('name-form').requestSubmit()`);
  };
  await evaluate("id('projects-head').querySelector('md-icon-button').click()");
  await ask("高二物理");
  await wait("id('name-error').textContent==='已有同名项目。'");
  await ask("英语");
  await wait("projects.some(p=>p.name==='英语') && !id('name-dialog').open");

  // Drag with the mouse: into a folded project, undo, and Escape.
  const dragTo = async (chat, project, release = true) => {
    const from = await center(row(chat)), to = await center(group(project));
    await mouse("mousePressed", from, 1);
    await mouse("mouseMoved", [from[0] + 10, from[1] + 4], 1);
    await mouse("mouseMoved", to, 1);
    if (release) await mouse("mouseReleased", to);
    return to;
  };
  await dragTo(ids.plain, ids.maths, false);
  assert.ok(await evaluate("document.querySelector('.drag-ghost').classList.contains('ready')"));
  await delay(750);
  assert.equal(await evaluate(`document.querySelectorAll('[data-project="${ids.maths}"] .history-item').length`), 1, "Waiting over a folded project opens it");
  await screenshot("drag");
  await key("Escape", 27);
  assert.ok(await evaluate("!document.querySelector('.drag-ghost') && id('sidebar').opened"));
  await mouse("mouseReleased", [600, 700]);
  assert.notEqual(await projectOf(ids.plain), ids.maths);
  await dragTo(ids.plain, ids.maths);
  await wait(`chats.get("${ids.plain}").project_id==="${ids.maths}"`);
  assert.ok(await evaluate("id('sidebar').opened && current.messages.length===0"), "Dropping does not open the chat");
  await wait("id('toast').textContent.includes('已移到「高二数学」')");
  await evaluate("id('toast').querySelector('button').click()");
  await wait(`projectOf(chats.get("${ids.plain}")).is_default`);
  assert.equal(await evaluate(`invoke("list_conversations").then(l=>l.find(c=>c.id==="${ids.plain}").project_id)`), await evaluate("defaultProject().id"));

  // Saving during a reply redraws the list, but not under an open menu or a drag.
  await evaluate(`${row(ids.plain)}.querySelector(".history-more").click(); renderHistory()`);
  await wait("document.querySelector('.history-actions[open]')?.childElementCount===3", "The menu was lost");
  await evaluate("document.querySelector('.history-actions[open]').open=false");
  await wait("!historyStale");
  await dragTo(ids.plain, ids.physics, false);
  await evaluate("renderHistory()");
  assert.ok(await evaluate("!!document.querySelector('.lifted')"));
  await key("Escape", 27);
  await mouse("mouseReleased", [600, 700]);
  assert.ok(await evaluate("!document.querySelector('.lifted') && !historyStale"));

  // The same move from the keyboard: the dialog.
  await evaluate(`chooseProject(chats.get("${ids.plain}"))`);
  await wait("id('move-dialog').open");
  await delay(300);
  await screenshot("move");
  await evaluate("id('move-dialog').close()");
  // Archive and restore. The archived project's chats stay.
  await evaluate(`setArchived(projectById("${ids.physics}"), true)`);
  await wait("document.querySelector('.fold-row.quiet')");
  assert.ok(await evaluate(`!document.querySelector('[data-chat="${ids.slope}"]')`));
  await evaluate("id('toast').querySelector('button').click()");
  await wait(`document.querySelector('[data-chat="${ids.slope}"]')`);
  // A new chat starts in the project it was asked for.
  await evaluate(`switchChat(null, "${ids.physics}").then(() => { addUser("新问题", []); pending = null; layout(); return historyQueue; }).then(() => true)`);
  assert.equal(await evaluate(`invoke("list_conversations").then(l=>l.find(c=>c.id===current.id).project_id)`), ids.physics);

  // Memory, first without statistics.
  await evaluate(`fake.sources={ m2: [{ turn_id: "t", anchor: null, conversation_id: "${ids.interval}" }], m1: [{ conversation_id: "${ids.interval}" }, { conversation_id: "${ids.slope}" }], m3: [{ conversation_id: "gone" }] }; openBoard("memory")`);
  await wait("document.querySelectorAll('.memory').length===5");
  assert.match(await evaluate("document.querySelector('.vault-card').textContent"), /向量条目—今日入库—检索耗时—数据库—/);
  await evaluate("fake.storage=true; space.load().then(() => openBoard('memory'))");
  await wait("document.querySelector('.vault-card')?.textContent.includes('309') && document.querySelectorAll('.source button').length>1");
  await delay(900);
  assert.equal(await evaluate("[...document.querySelectorAll('.memory-group h2')].map(n=>n.firstChild.data).join()"), "置顶,容易卡住的地方,喜欢的学习方式,目标,最近的事");
  assert.deepEqual(await overflow(), []);
  await screenshot("memory");
  const pixels = () => evaluate("(() => { const c=document.querySelector('.cloud'); return c.toDataURL().length + c.toDataURL().slice(-400); })()");
  let before = await pixels();
  await delay(300);
  assert.notEqual(await pixels(), before, "The cloud turns");
  // The download of the memory model, and its failure.
  const model = (state) => evaluate("modelEvent(" + JSON.stringify({ state, received: 50e6, total: 135390915 }) + ")");
  assert.equal(await evaluate("id('memory-model').textContent"), "");
  await model("downloading");
  await wait("id('memory-model').textContent==='正在准备 36%'");
  await screenshot("memory-model");
  await model("failed");
  await wait("id('memory-model').querySelector('button')?.textContent==='没有下载成功，重试'");
  assert.deepEqual(await overflow(), []);
  await evaluate("fake.model={ state: 'failed', received: 0, total: 135390915 }; setLanguage('en')");
  await wait("/^Download failed/.test(id('memory-model')?.textContent)");
  await evaluate("fake.model=null; setLanguage('zh-CN')");
  await model("ready");
  await wait("document.querySelector('.vault-card') && id('memory-model').textContent===''");
  await evaluate("document.documentElement.dataset.motion='reduce'");
  await delay(200);
  before = await pixels();
  await delay(300);
  assert.equal(await pixels(), before, "Reduced motion stops the cloud");
  await evaluate("document.documentElement.dataset.motion='system'");
  await evaluate(`document.querySelector('[data-memory=m2] [title="修改"]').click()`);
  await wait("document.activeElement.localName==='textarea'");
  await screenshot("memory-edit");
  await evaluate("document.activeElement.value='求闭区间最值时要看端点。'");
  await key("Enter", 13);
  await wait("document.querySelector('[data-memory=m2] p')?.textContent==='求闭区间最值时要看端点。'");
  await evaluate(`document.querySelector('[data-memory=m4] [title="置顶"]').click()`);
  await wait("document.querySelector('.memory-group').querySelectorAll('.memory').length===2");
  await evaluate(`document.querySelector('[data-memory=m5] [title="删除"]').click()`);
  await wait("id('ask-dialog').open");
  await delay(250);
  await screenshot("memory-delete");
  await evaluate("id('ask-cancel').click()");
  await wait("!id('ask-dialog').open");
  assert.equal(await evaluate("fake.notes.length"), 5, "Cancelling keeps the note");
  await evaluate("const q=document.querySelector('.search input'); q.value='端点'; q.oninput()");
  await wait("document.querySelectorAll('.memory').length===1");
  await evaluate("q.value='化学'; q.oninput()");
  await wait("document.querySelector('#memory-list .empty')");
  await evaluate("memoryBoard.query=''; document.querySelector('.switch-line md-switch').click()");
  await wait("document.querySelector('.notice')?.textContent.includes('这 5 条都还在') && fake.on===false");
  await delay(300);
  await screenshot("memory-off");
  await evaluate("document.querySelector('[data-memory=m2] .link').click()");
  await wait(`board===null && current.id==="${ids.interval}" && document.querySelectorAll('.message').length===2`);

  // Files. The thumbnails and the text come from the real attachment store.
  // Before any answer is replaced: the files of one chat only.
  assert.ok(await evaluate(`invoke("list_files", { conversation_id: "${ids.slope}" }).then((r) => r.length > 0 && r.every((f) => f.conversation_id === "${ids.slope}"))`));
  await evaluate(`invoke("list_files", {}).then((rows) => { fake.photos = { chat: "${ids.slope}", ids: rows.filter((f) => f.conversation_id==="${ids.slope}").map((f) => f.id) }; openBoard("files"); })`);
  await wait("document.querySelectorAll('.file-card').length===3 && document.querySelectorAll('.file-thumb img').length===2 && document.querySelector('.file-thumb pre')");
  assert.match(await evaluate("id('space-meter').textContent"), /32%3\.2 GB \/ 10 GB/);
  assert.equal(await evaluate("document.querySelector('#space-meter .ring').clientWidth"), 36);
  assert.deepEqual(await overflow(), []);
  await screenshot("files");
  assert.ok(await evaluate("invoke('list_files', { kind: 'text' }).then(([f]) => invoke('open_file', { id: f.id, preview: true })).then((f) => f.text.startsWith('闭区间') && !('images' in f))"));
  // A PDF kept only as pictures has no file for another app: it opens here.
  await evaluate("fake.fail={ open_in_system: '无法用系统程序打开此 PDF' }; fileBoard.view({ kind: 'pdf', id: fake.photos.ids[0] }, '旧讲义.pdf'); true");
  await wait("id('file-view').open && id('file-content').querySelector('img')", "The old PDF did not open");
  await evaluate("fake.fail=null; id('file-view').close()");
  await wait("!id('file-view').open");
  await evaluate("document.querySelector('[data-kind=image].file-thumb').click()");
  await wait("id('file-view').open && id('file-content').querySelector('img')");
  await evaluate("id('file-view').close()");
  await wait("!id('file-view').open");
  await evaluate("document.querySelector('[data-kind=camera].file-thumb').click()");
  await wait("id('file-view').open && id('file-content').querySelectorAll('.shots img').length===2");
  await delay(300);
  await screenshot("photos");
  await evaluate("id('file-view').close()");
  await evaluate("document.querySelector('.kinds [data-kind=text]').click()");
  await wait("document.querySelectorAll('.file-card').length===1");
  await evaluate("document.querySelector('.file-card .file-more').click()");
  await wait("document.querySelector('.file-card md-menu').open");
  await evaluate("[...document.querySelectorAll('.file-card md-menu-item')].at(-1).click()");
  await wait("id('ask-dialog').open && id('ask-ok').classList.contains('danger')");
  await evaluate("id('ask-form').requestSubmit()");
  await wait("document.querySelector('#file-list .empty')", "The text file was not deleted");
  assert.equal(await evaluate("invoke('list_files', {}).then(r=>r.length)"), 3);
  await evaluate("openBoard(null)");
  await wait("document.querySelector('.message.user').textContent.includes('附件已删除')", "The open chat still shows the file");
  await evaluate(`fileBoard.kind=''; openBoard('files')`);
  await wait("document.querySelector('[data-kind=camera].file-thumb')");
  await evaluate("window.removing=fileBoard.remove({kind:'camera',count:2,conversation_id:fake.photos.chat},'学习时拍的画面'); true");
  await wait("id('ask-dialog').open");
  await evaluate("id('ask-form').requestSubmit()");
  await wait("fake.deleted");
  assert.deepEqual(await evaluate("fake.deleted.slice().sort()"), await evaluate("fake.photos.ids.slice().sort()"));

  // At start the event can be lost: the first reading reminds as well, and only once.
  await evaluate("openBoard(null); id('toast').hidden=true; fake.state.camera=7.92e9; Object.assign(space, { stats: null, told: 'ok', notice: '' }); space.load().then(() => true)");
  assert.ok(await evaluate("!id('toast').hidden && id('toast').textContent.includes('存储空间用了 92%')"));
  await evaluate("id('toast').hidden=true; space.load().then(() => true)");
  assert.ok(await evaluate("id('toast').hidden"));
  await evaluate("id('toast').replaceChildren(); fake.state.camera=1.92e9; space.load().then(() => true)");

  // Almost full: a reminder, held back while studying live. Full: ask, and delete only on yes.
  const event = (state) => evaluate("space.notice=" + JSON.stringify(state) + "; space.load().then(() => true)");
  await evaluate("openBoard(null); fake.state.camera=7.92e9; live=true; layout()");
  await event("near");
  assert.ok(!(await evaluate("id('toast').textContent")).includes("存储空间"));
  await evaluate("live=false; layout(); space.tell()");
  assert.match(await evaluate("id('toast').textContent"), /存储空间用了 92%去清理/);
  await evaluate("fake.state.camera=8.82e9");
  await event("full");
  await wait("id('clean-dialog').open");
  await delay(300);
  await screenshot("clean");
  assert.deepEqual(await overflow(), []);
  assert.equal(await evaluate("document.activeElement.id"), "clean-later");
  await key("Escape", 27);
  await wait("!id('clean-dialog').open && !space.asking");
  assert.ok(await evaluate("!fake.calls.some(([name]) => name==='storage_clean')"), "Nothing is deleted without a yes");
  // Attachments are refused, the typed question stays.
  await evaluate("id('prompt').value='写好的问题'; importFiles([new File(['一段文字'],'新.txt',{type:'text/plain'})]).then(() => true)");
  await wait("id('clean-dialog').open");
  assert.deepEqual(await evaluate("[draftFiles.length, id('prompt').value, importing]"), [0, "写好的问题", 0]);
  // A list is good for ten minutes. After that a yes deletes nothing: a new list is shown.
  // Only the code counts: the backend may reword its message.
  await evaluate("fake.fail={ storage_clean: { code: 'clean_failed', message: '换过的说法' } }; window.plans=fake.plans; id('clean-form').requestSubmit()");
  await wait("fake.plans===plans+1 && id('clean-dialog').open && id('clean-form').textContent.includes('刚才没有清理成功，请重新确认。')", "No new list after a failure");
  await evaluate("fake.fail={ storage_clean: { code: 'plan_expired', message: '换过的说法' } }; window.plans=fake.plans; id('clean-form').requestSubmit()");
  await wait("fake.plans===plans+1 && id('clean-dialog').open && id('clean-form').textContent.includes('清单已过期，请重新确认。')", "No new list");
  await delay(300);
  await screenshot("clean-expired");
  assert.ok(await evaluate("fake.state.camera===8.82e9"));
  await evaluate("fake.fail=null; id('clean-form').requestSubmit()");
  await wait("fake.calls.some(([name]) => name==='storage_clean') && !space.asking && !space.full");
  await evaluate("importFiles([new File(['一段文字'],'新.txt',{type:'text/plain'})]).then(() => true)");
  assert.equal(await evaluate("draftFiles.length"), 1, "Room again without a restart");
  await evaluate("clearDraft()");

  // If saving is refused for lack of room, the question is kept, and the files that did fit.
  // The backend stores all but the refused files, then answers storage_full.
  await evaluate(`(async () => {
    const real = window.fetch;
    window.fetch = async (url, options) => {
      if (!String(url).endsWith("save_conversation")) return real(url, options);
      const body = JSON.parse(options.body), big = (f) => f.name === "大.txt";
      if (!body.data.files.some(big)) return real(url, options);
      body.data.files = body.data.files.filter((f) => !big(f));
      for (const { message } of body.data.changes) message.attachments = message.attachments?.filter((f) => !big(f));
      await real(url, { ...options, body: JSON.stringify(body) });
      return new Response('{"code":"storage_full","message":"换过的说法"}', { headers: { "Content-Type": "application/json", "Tauri-Response": "error" } });
    };
    await switchChat(null);
    addUser("只留下问题", [{ id: makeId(), name: "大.txt", images: [], text: "x" }, { id: makeId(), name: "本轮纸面.jpg", images: ["data:image/jpeg;base64,/9j/"], text: "", camera: true }]);
    pending = null;
    layout();
    await historyQueue;
    window.fetch = real;
  })()`);
  assert.deepEqual(await evaluate("invoke('read_conversation', { id: current.id }).then(r => r.map(x => [x.message.text, x.message.attachments.map(a => a.name).join()]))"), [["只留下问题", "本轮纸面.jpg"]]);
  assert.equal(await evaluate("current.messages[0].attachments.map(a => a.name).join()"), "本轮纸面.jpg");
  await wait("id('clean-dialog').open");
  await evaluate("id('clean-dialog').close()");
  await wait("!space.asking");

  // Settings: a limit that is too small asks first, and "not now" keeps the old one.
  await evaluate("settings.open('storage')");
  await wait("id('settings').open && id('storage-limit')");
  await delay(400);
  await screenshot("storage");
  await evaluate("id('storage-limit').value='2000000000'; id('storage-limit').onchange()");
  assert.ok(await evaluate("!!document.querySelector('.cut-note')"));
  await evaluate("id('save-settings').click()");
  await wait("id('clean-dialog').open");
  await delay(300);
  await screenshot("storage-smaller");
  await evaluate("id('clean-dialog').close()");
  await wait("!space.asking");
  assert.equal(await evaluate("fake.state.limit"), 10e9);
  await evaluate("id('storage-limit').value='20000000000'; id('storage-limit').onchange(); id('save-settings').click()");
  await wait("fake.state.limit===20e9 && id('save-note').textContent==='设置已保存'");
  await evaluate("settings.dialog.close()");
  await wait("!id('settings').open");

  // English, dark and light, at the smallest window.
  await size(760, 570);
  for (const theme of ["light", "dark"]) {
    await evaluate("setLanguage('en'); fake.state.camera=8.5e9; fake.state.limit=10e9; space.load().then(() => { openBoard('files'); document.documentElement.dataset.theme=" + JSON.stringify(theme) + "; })");
    await wait("document.querySelector('.file-card') && document.querySelector('.notice')");
    await delay(400);
    assert.deepEqual(await overflow(), [], "files " + theme);
    await screenshot("files-en-" + theme);
    await evaluate("openBoard('memory')");
    await wait("document.querySelector('.memory')");
    await delay(900);
    assert.deepEqual(await overflow(), [], "memory " + theme);
    const left = await evaluate("document.querySelector('.board-head').textContent + document.querySelector('.memory-cards').textContent");
    assert.ok(!/[\u4e00-\u9fff]/.test(left), left);
    await screenshot("memory-en-" + theme);
    await evaluate("id('menu').click()");
    await delay(500);
    assert.deepEqual(await overflow(), [], "sidebar " + theme);
    await screenshot("sidebar-en-" + theme);
    await evaluate("closeSidebar()");
    await delay(300);
  }
  // What the backend writes in Chinese: an error, and the line left by a deleted file.
  assert.equal(await evaluate("uiError('导出失败')"), "Could not export");
  assert.equal(await evaluate("uiError({ code: 'export_failed', message: '导出失败' })"), "Could not export");
  assert.equal(await evaluate("uiError('请等本轮回答或实时学习结束后再删除附件。')"), "Wait until this reply or the live session ends, then delete it.");
  await evaluate("switchChat(" + JSON.stringify(ids.interval) + ")");
  await wait("document.querySelector('.message.user')?.textContent.includes('Attachment deleted')");
  assert.ok(!(await evaluate("document.querySelector('.message.user').textContent")).includes("附件已删除"));
  assert.ok(await evaluate("current.messages[0].attachment_deleted && !current.messages[0].text.includes('附件已删除')"));
  // The same words typed by the student stay as they are.
  assert.equal(await evaluate("shownText({ role: 'user', text: '为什么显示\\n附件已删除' })"), "为什么显示\n附件已删除");
  // PDFs, through the real commands: before sending, then the preview of the stored file.
  const text = async (note) => {
    await wait("id('file-view').open && id('file-content').querySelector('pre')?.textContent===" + JSON.stringify(note), "No note: " + note);
    await delay(300);
    await evaluate("id('file-view').close()");
    await wait("!id('file-view').open");
    await delay(300);
  };
  const pdf = Buffer.from(handoutPDF(["Interval", "Endpoints", "Vertex"]), "latin1").toString("base64");
  await evaluate(`(async () => {
    const bytes = Uint8Array.from(atob("${pdf}"), (c) => c.charCodeAt(0));
    await switchChat(null);
    await importFiles([new File([bytes], "lesson.pdf", { type: "application/pdf" })]);
    if (!draftFiles[0]?.pending_pdf) throw Error("not pending: " + JSON.stringify(draftFiles));
    draftFiles[0].text = draftFiles[0].text.replace("编号", "号码");
    viewFile(draftFiles[0]);
  })()`);
  await text("The PDF is ready. You can preview it after sending.");
  await evaluate("setLanguage('zh-CN'); viewFile(draftFiles[0])");
  await text("PDF 已就绪，发送后可预览");
  await evaluate("clearDraft(); setLanguage('en')");
  await evaluate(`(async () => {
    const bytes = "${pdf}", file = await invoke("prepare_pdf", { name: "lesson.pdf", chat: current.id, data: bytes });
    addUser("看一下讲义", [file]);
    pending = null;
    layout();
    await historyQueue;
    const stored = await invoke("read_attachment", { chat: current.id, id: file.id });
    if (stored.pending_pdf || stored.text || !stored.images.length) throw Error(JSON.stringify(stored).slice(0, 200));
    window.pdfPages = stored.preview.total;
    viewFile(stored);
  })()`);
  const pages = await evaluate("pdfPages");
  assert.equal(pages, 3);
  await text("Preview of page 1 of " + pages);
  await evaluate("setLanguage('zh-CN')");
  await evaluate("loadFile(current.messages[0].attachments[0].id).then(viewFile)");
  await text("第 1 页预览，共 " + pages + " 页");
  // Empty states.
  await evaluate("setLanguage('zh-CN'); fake.notes=[]; openBoard('memory')");
  await wait("document.querySelector('#memory-list blockquote')");
  await delay(300);
  await screenshot("memory-empty");
  console.log("Verified projects, dragging, both boards, storage limits and cleaning up.");
}
