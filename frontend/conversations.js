"use strict";
// Serialize this window's database operations. Each save upserts only newly added
// messages or the streaming reply; other windows can append to the same conversation.
let historyQueue = Promise.resolve();
function historyWork(work) {
  const result = historyQueue.then(work);
  historyQueue = result.catch(() => {});
  return result;
}
const messageKeys = new WeakMap(), chatWrites = new WeakMap();

async function importHistory() {
  const marker = "studypal.desktop.history.sqlite";
  if (localStorage.getItem(marker)) return;
  const raw = localStorage.getItem("studypal.desktop.history");
  if (raw === null) return;
  const chats = JSON.parse(raw);
  if (!Array.isArray(chats)) throw Error("对话存储失败，请重试。");
  // Stage one attachment per IPC call. A large archive never has to be encoded
  // as a single base64-filled IPC payload on the WebView thread.
  const files = [], seen = new Set();
  for (const chat of chats) {
    if (typeof chat?.id !== "string" || !Array.isArray(chat.messages)) continue;
    for (const message of chat.messages) {
      if (!Array.isArray(message?.attachments)) continue;
      for (const ref of message.attachments) {
        if (typeof ref?.id !== "string" || seen.has(ref.id)) continue;
        seen.add(ref.id);
        const file = await fileTransaction("readonly", store => store.get(ref.id));
        if (file?.chat === chat.id && typeof file.name === "string" &&
            typeof file.text === "string" && Array.isArray(file.images) &&
            file.images.every(url => typeof url === "string")) {
          files.push(await invoke("stage_legacy_file", { chat: chat.id, file }));
        } else {
          invoke("diag_log", { module: "history", message: "missing or malformed legacy attachment" }).catch(() => {});
        }
      }
    }
  }
  await invoke("import_legacy_history", { chats, files });
  localStorage.setItem(marker, "1");
}

function noteRow(message, id, anchor) {
  messageKeys.set(message, { id, anchor, json: JSON.stringify(message) });
}

async function readChat(summary) {
  const rows = await invoke("read_conversation", { id: summary.id });
  const messages = rows.map(({ id, anchor, message }) => {
    noteRow(message, id, anchor);
    return message;
  });
  const chat = { ...summary, messages };
  chatWrites.set(chat, { saved: true, count: messages.length, dirty: new Map() });
  return chat;
}

// Take files that could not be stored out of a chat's messages.
function leaveOut(chat, state, files) {
  const gone = new Set(files.map(f => f.id));
  const strip = message => {
    if (message.attachments?.some(a => gone.has(a.id))) message.attachments = message.attachments.filter(a => !gone.has(a.id));
  };
  for (const row of state.dirty.values()) strip(row.message);
  for (const message of chat.messages) {
    if (!message.attachments?.some(a => gone.has(a.id))) continue;
    strip(message);
    messageKeys.get(message).json = JSON.stringify(message);
    messageNodes.delete(message);
  }
  if (chat.id === current.id) renderMessages();
}

function saveChat(chat, live) {
  let state = chatWrites.get(chat);
  if (!state) {
    state = { saved: false, count: 0, dirty: new Map() };
    chatWrites.set(chat, state);
  }
  // Existing UI mutations append to the list or update the last reply's text/timing.
  for (let i = Math.max(0, state.count - 1); i < chat.messages.length; i++) {
    const message = chat.messages[i], prior = messageKeys.get(message);
    const json = JSON.stringify(message);
    if (prior?.json === json) continue;
    const id = prior?.id || makeId();
    const previous = messageKeys.get(chat.messages[i - 1]);
    const anchor = prior?.anchor || (message.role === "user" ? id : previous?.anchor || id);
    messageKeys.set(message, { id, anchor, json });
    state.dirty.set(id, { id, anchor, message: JSON.parse(json) });
  }
  state.count = chat.messages.length;
  return historyWork(async () => {
    const changes = [...state.dirty.values()];
    const files = changes.flatMap(c => (c.message.attachments || []).map(ref => fileMemory.get(ref.id)).filter(Boolean));
    let refused = false;
    try {
      await invoke("save_conversation", { data: {
        id: chat.id, title: chat.title, named: !!chat.named, updated: chat.updated,
        live, create: !state.saved, changes, files,
        ...(!state.saved && chat.project_id && { project_id: chat.project_id }),
      } });
    } catch (err) {
      if (err?.code !== "storage_full") throw err;
      // The text is stored, and so are the photos of a running session. Drop only what the
      // database did not take, so that a later save does not bring it back.
      const rows = await invoke("read_conversation", { id: chat.id });
      const kept = new Set(rows.flatMap(r => (r.message.attachments || []).map(a => a.id)));
      leaveOut(chat, state, files.filter(f => !kept.has(f.id)));
      refused = true;
    }
    state.saved = true;
    for (const row of changes) {
      if (state.dirty.get(row.id) === row) state.dirty.delete(row.id);
    }
    for (const file of files) fileMemory.delete(file.id);
    if (refused) space.refused();
  });
}
