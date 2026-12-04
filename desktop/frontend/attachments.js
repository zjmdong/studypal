"use strict";
const fileMemory = new Map();
let fileDB;
function openFiles() {
  return (fileDB ||= new Promise((resolve, reject) => {
    const req = indexedDB.open("studypal.files", 1);
    req.onupgradeneeded = () =>
      req.result
        .createObjectStore("files", { keyPath: "id" })
        .createIndex("chat", "chat");
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  }).catch((error) => {
    fileDB = null;
    throw error;
  }));
}
async function fileTransaction(mode, work) {
  const db = await openFiles();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("files", mode);
    const request = work(tx.objectStore("files"));
    tx.oncomplete = () => resolve(request?.result);
    tx.onabort = tx.onerror = () => reject(tx.error);
  });
}
function rememberFiles(chat, files) {
  for (const file of files) fileMemory.set(file.id, { ...file, chat });
  if (files.length)
    fileTransaction("readwrite", (store) => {
      for (const file of files) store.put({ ...file, chat });
    })
      .then(() => files.forEach((file) => fileMemory.delete(file.id)))
      .catch(() => toast("附件目前只保存在本次窗口内。"));
  return files.map(({ id, name }) => ({ id, name }));
}
async function removeChatFiles(chat) {
  for (const [id, file] of fileMemory)
    if (file.chat === chat) fileMemory.delete(id);
  await fileTransaction("readwrite", (store) => {
    const cursor = store.index("chat").openCursor(IDBKeyRange.only(chat));
    cursor.onsuccess = () => {
      const row = cursor.result;
      if (row) {
        row.delete();
        row.continue();
      }
    };
  });
}
function toDataURL(file) {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = () => reject(Error("无法读取文件"));
    r.readAsDataURL(file);
  });
}
async function prepareFile(file) {
  if (file.size > 10 * 1024 * 1024) throw Error("单个附件最大为 10 MB");
  const item = { id: makeId(), name: file.name, images: [], text: "" };
  if (/^image\/(png|jpeg|webp)$/.test(file.type)) {
    const bitmap = await createImageBitmap(file);
    try {
      const scale = Math.min(1, 2000 / Math.max(bitmap.width, bitmap.height));
      if (scale === 1 && file.size < 1500000)
        item.images.push(await toDataURL(file));
      else {
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1, Math.round(bitmap.width * scale));
        canvas.height = Math.max(1, Math.round(bitmap.height * scale));
        const ctx = canvas.getContext("2d");
        ctx.fillStyle = "white";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
        item.images.push(canvas.toDataURL("image/jpeg", 0.9));
      }
    } finally {
      bitmap.close();
    }
  } else if (/\.pdf$/i.test(file.name)) {
    item.images = await invoke("pdf_pages", {
      data: (await toDataURL(file)).split(",")[1],
    });
  } else if (/\.(md|txt|csv)$/i.test(file.name)) {
    item.text = new TextDecoder("utf-8", { fatal: true }).decode(
      await file.arrayBuffer(),
    );
    if (item.text.length > 40000 || !item.text.trim())
      throw Error("文本附件需要 1–40000 字");
  } else throw Error("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件");
  return item;
}
function makeAttachmentButton(item, open) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "file-chip";
  const ext = item.name.split(".").pop().toLowerCase();
  btn.title = item.name;
  btn.setAttribute("aria-label", tr("查看附件 {name}", { name: item.name }));
  if (item.images?.[0] && ext !== "pdf") {
    const thumb = new Image();
    thumb.src = item.images[0];
    thumb.alt = "";
    btn.append(thumb);
  } else {
    const badge = document.createElement("span");
    badge.className = "format-icon";
    badge.dataset.format = ext;
    const format = document.createElement("b");
    format.textContent =
      { pdf: "PDF", txt: "TXT", md: "MD", csv: "CSV" }[ext] || "FILE";
    badge.append(icon("file"), format);
    btn.append(badge);
  }
  btn.onclick = open;
  return btn;
}
function viewFile(item) {
  const dialog = id("file-view"),
    content = id("file-content");
  id("file-title").textContent = item.name;
  content.replaceChildren();
  for (const [index, url] of item.images.entries()) {
    const img = new Image();
    img.src = url;
    img.alt = item.name + " " + (index + 1);
    content.append(img);
  }
  if (item.text) {
    const pre = document.createElement("pre");
    pre.textContent = item.text;
    content.append(pre);
  }
  dialog.showModal();
}
function loadFile(id) {
  return fileMemory.has(id)
    ? Promise.resolve(fileMemory.get(id))
    : fileTransaction("readonly", (store) => store.get(id));
}
function showMessageFiles(node, refs) {
  if (!refs?.length) return;
  const strip = document.createElement("div");
  strip.className = "attachments";
  node.append(strip);
  for (const ref of refs) {
    const slot = document.createElement("span");
    slot.className = "attachment-slot";
    slot.setAttribute("aria-label", ref.name);
    strip.append(slot);
    loadFile(ref.id)
      .then((item) => {
        if (item && slot.isConnected)
          slot.replaceWith(makeAttachmentButton(item, () => viewFile(item)));
      })
      .catch(() => {
        slot.title = tr("本机附件暂不可用");
      });
  }
}
let draftFiles = [],
  draftGeneration = 0,
  importing = 0,
  previewDraft = false;
function clearDraft() {
  draftFiles = [];
  draftGeneration++;
  importing = 0;
  previewDraft = false;
  paintDraft();
}
function paintDraft() {
  const list = id("draft-files");
  list.replaceChildren();
  for (const file of draftFiles) {
    const wrapper = document.createElement("div");
    wrapper.className = "draft-chip";
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "×";
    remove.setAttribute("aria-label", tr("移除{name}", { name: file.name }));
    remove.onclick = () => {
      draftFiles = draftFiles.filter((f) => f !== file);
      paintDraft();
      layout();
    };
    wrapper.append(
      makeAttachmentButton(file, () => viewFile(file)),
      remove,
    );
    list.append(wrapper);
  }
  list.hidden = !draftFiles.length;
  const hasText = !!id("prompt").value.trim();
  if (!hasText) previewDraft = false;
  id("toggle-preview").hidden = !hasText;
  id("toggle-preview").textContent = tr(previewDraft ? "编辑" : "预览");
  id("prompt").hidden = previewDraft;
  id("draft-preview").hidden = !previewDraft;
  if (previewDraft) renderRichText(id("draft-preview"), id("prompt").value);
}
async function importFiles(files) {
  const generation = draftGeneration;
  importing++;
  layout();
  try {
    for (const file of files) {
      if (generation !== draftGeneration) break;
      if (draftFiles.length >= 6) throw Error("每条消息最多 6 个附件");
      const item = await prepareFile(file);
      if (generation !== draftGeneration) break;
      const pages = [...draftFiles, item].flatMap((f) => f.images);
      if (
        pages.length > 12 ||
        pages.reduce((sum, p) => sum + p.length, 0) > 20 * 1024 * 1024
      )
        throw Error("请减少本轮图片或 PDF 页数");
      draftFiles.push(item);
      paintDraft();
    }
  } catch (err) {
    if (generation === draftGeneration) toast(String(err.message || err));
  } finally {
    if (generation === draftGeneration) {
      importing--;
      layout();
    }
  }
}
function wireAttachments() {
  const attach = id("attach"),
    menu = id("attach-menu"),
    form = id("compose");
  function setMenu(open) {
    menu.hidden = !open;
    attach.setAttribute("aria-expanded", String(open));
    if (open) id("pick-images").focus();
  }
  attach.onclick = () => setMenu(menu.hidden);
  for (const [button, input] of [
    ["pick-images", "image-picker"],
    ["pick-files", "file-picker"],
  ]) {
    id(button).onclick = () => {
      setMenu(false);
      attach.focus();
      id(input).click();
    };
  }
  document.addEventListener("pointerdown", (e) => {
    if (!menu.contains(e.target) && !attach.contains(e.target)) setMenu(false);
  });
  menu.onkeydown = (e) => {
    if (e.key === "Escape") {
      setMenu(false);
      attach.focus();
    }
    if (["ArrowDown", "ArrowUp"].includes(e.key)) {
      e.preventDefault();
      (document.activeElement === id("pick-images")
        ? id("pick-files")
        : id("pick-images")
      ).focus();
    }
  };
  form.addEventListener("focusout", (e) => {
    if (e.relatedTarget && !form.contains(e.relatedTarget)) setMenu(false);
  });
  const hasFiles = (e) => e.dataTransfer?.types.includes("Files");
  const dropState = (on) => {
    id("drop-layer").hidden = !on;
  };
  document.addEventListener("dragover", (e) => {
    if (hasFiles(e)) e.preventDefault();
  });
  document.addEventListener("drop", (e) => {
    if (hasFiles(e)) e.preventDefault();
    dropState(false);
  });
  form.ondragover = (e) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    const enabled = !id("compose-fields").inert && !pending && !importing;
    e.dataTransfer.dropEffect = enabled ? "copy" : "none";
    dropState(enabled);
  };
  form.ondragleave = (e) => {
    if (!form.contains(e.relatedTarget)) dropState(false);
  };
  form.ondrop = (e) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dropState(false);
    setMenu(false);
    if (!id("compose-fields").inert && !pending && !importing)
      importFiles([...e.dataTransfer.files]);
  };
  id("image-picker").onchange = id("file-picker").onchange = (e) => {
    const files = Array.from(e.target.files);
    e.target.value = "";
    importFiles(files);
  };
  id("compose").addEventListener("paste", (e) => {
    if (e.clipboardData.files.length) {
      e.preventDefault();
      importFiles(Array.from(e.clipboardData.files));
    }
  });
  id("toggle-preview").onclick = () => {
    previewDraft = !previewDraft;
    paintDraft();
    if (!previewDraft) id("prompt").focus();
  };
  id("close-file").onclick = () => id("file-view").close();
  id("file-view").addEventListener("close", () =>
    id("file-content").replaceChildren(),
  );
}
