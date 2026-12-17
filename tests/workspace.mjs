import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";

function worksheetPDF() {
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 120] /Contents 4 0 R >>",
    "<< /Length 16 >>\nstream\n10 10 30 25 re f\nendstream",
  ];
  let pdf = "%PDF-1.4\n";
  const offsets = [0];
  for (const [i, obj] of objects.entries()) {
    offsets.push(pdf.length);
    pdf += i + 1 + " 0 obj\n" + obj + "\nendobj\n";
  }
  const start = pdf.length;
  pdf += "xref\n0 5\n0000000000 65535 f \n";
  for (const pos of offsets.slice(1))
    pdf += String(pos).padStart(10, "0") + " 00000 n \n";
  return (
    pdf +
    "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n" +
    start +
    "\n%%EOF\n"
  );
}

// This test profile is isolated from the student's data. Exercise all three
// user-configurable protocols locally, including the authenticated request bodies.
export async function workspaceChecks(evaluate, until, screenshot, dropFile) {
  const calls = [];
  const speechRequests = () => calls.filter(c => c.path === "/v1/audio/speech").length;
  let holdSpeech = false, speechClosed = false;
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = Buffer.concat(chunks).toString();
    if (req.headers.authorization !== "Bearer fixture-only") {
      res.writeHead(401).end();
      return;
    }
    calls.push({ path: req.url, body });
    if (req.url === "/v1/audio/transcriptions") {
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify({ text: "测试语音" }));
      return;
    }
    if (req.url === "/v1/audio/speech") {
      res.setHeader("Content-Type", "audio/pcm");
      if (holdSpeech) {
        res.once("close", () => { speechClosed = true; });
        res.write(Buffer.alloc(96000));
        return;
      }
      res.end(Buffer.alloc(9600));
      return;
    }
    if (req.url !== "/v1/chat/completions") {
      res.writeHead(404).end();
      return;
    }
    const input = JSON.parse(body);
    if (JSON.stringify(input.messages.at(-1)).includes("延迟反馈"))
      await delay(1500);
    const sentences = [
        {
          display: "先看**等号左边**。$\\frac{a}{b}$",
          speech: "先看等号左边。",
        },
    ];
    if (holdSpeech) sentences.push({ display: "再看右边。", speech: "再看右边。" });
    const reply = JSON.stringify({ sentences });
    const delta = JSON.stringify({ choices: [{ delta: { content: reply } }] });
    res.setHeader("Content-Type", "text/event-stream");
    res.end("data: " + delta + "\n\ndata: [DONE]\n\n");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const url = "http://127.0.0.1:" + server.address().port + "/v1";
  const click = (q) =>
    evaluate("document.querySelector(" + JSON.stringify(q) + ").click()");
  const set = (q, value) =>
    evaluate(
      "(()=>{const e=document.querySelector(" +
        JSON.stringify(q) +
        ");e.value=" +
        JSON.stringify(value) +
        ";e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}));})()",
    );
  const wait = (expr, msg) => until(() => evaluate(expr), 25000, msg);
  try {
    await evaluate("localStorage.clear();location.reload()");
    await wait(
      "Boolean(document.getElementById('profile')?.onclick)",
      "Workspace did not reload",
    );
    await screenshot("home");
    await click("#menu");
    await click("#profile");
    await wait(
      "document.querySelector('[name=camera]').options.length>1",
      "Actual cameras unavailable",
    );
    await set("[name=nickname]", "测试同学");
    await set("[name=theme]", "light");
    await set("[name=motion]", "reduce");
    await click("[data-tab=chat]");
    await set("[name=preferences]", "先看符号");
    await click("#add-config");
    await set("#name-value", "实验老师");
    await click("#name-form [type=submit]");
    await set("#config-prompt", "每句话仅讲一个理由。");
    await set("#tutor-config", "小派老师");
    assert(
      !(await evaluate("id('config-prompt').value")).includes("仅讲一个理由"),
    );
    await set("#tutor-config", "实验老师");
    await wait(
      "id('effective-prompt').value.includes('每句话仅讲一个理由。')",
      "Prompt preview stale",
    );
    const exactPrompt = await evaluate("id('effective-prompt').value");
    assert(exactPrompt.includes("先看符号"));
    await click("[data-tab=voice]");
    await set("[name=voice]", "tide");
    await set("[name=rate]", "1.2");
    await set("[name=volume]", "40");
    await click("[name=speak]");
    await click("[data-tab=api]");
    for (const type of ["chat", "asr", "tts"]) {
      await set("#api-service", type);
      assert.equal(
        await evaluate("id('api-url').value"),
        "https://api.deepseek.com" +
          {
            chat: "/chat/completions",
            asr: "/v1/tools/asr",
            tts: "/v1/tools/tts",
          }[type],
      );
      await wait(
        "id('api-key').value.startsWith('•')",
        "Project key not masked",
      );
      if (type !== "chat")
        assert(await evaluate("id('api-model').value.includes('服务内置')"));
      await click("#reveal-key");
      await wait(
        "id('api-key').type==='text' && id('api-key').value.length>12 && !id('api-key').value.includes('•')",
        "Project key not available on explicit reveal",
      );
      await set("#api-url", url);
      assert.equal(await evaluate("id('api-key').value.length"), 0);
      await set("#api-model", "fixture-" + type);
      await set("#api-key", "fixture-only");
      await click("#check-api");
      await wait(
        "id('api-feedback').textContent.includes('连接成功')",
        "Connection test failed for " + type,
      );
    }
    await click("[data-tab=voice]");
    await screenshot("settings");
    await click("#listen-voice");
    await wait(
      "id('voice-feedback').textContent==='试听结束'",
      "Cloud preview did not play",
    );
    await click("#save-settings");
    await wait(
      "id('settings').open && id('save-note').textContent===tr('设置已保存') && document.documentElement.dataset.theme==='light'",
      "Preferences did not apply",
    );
    await click("#close-settings");
    assert.equal(
      await evaluate("JSON.stringify(localStorage).includes('fixture-only')"),
      false,
    );
    await click("[data-example=algebra]");
    await wait(
      "document.querySelector('.message.assistant')?.textContent.includes('等号左边') && !pending",
      "Real text request did not reach conversation",
    );
    const sampleTurn = JSON.parse(calls.filter((c) => c.path.endsWith("completions")).at(-1).body).messages.at(-1);
    assert.ok(sampleTurn.content.some((p) => p.image_url?.url.startsWith("data:image/png;base64,")));
    assert.ok(sampleTurn.content.some((p) => p.text?.includes("圈出的这一项")));
    assert.equal(await evaluate("current.messages[0].attachments[0].name"), "展开草稿.png");
    await click("#attach");
    assert(
      await evaluate(
        "id('attach-menu').open && !!id('pick-images') && !!id('pick-files')",
      ),
    );
    await evaluate(
      "id('pick-images').dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))",
    );
    await dropFile();
    await wait(
      "draftFiles[0]?.name === 'workspace-home.png'",
      "WebView did not receive the dragged disk file",
    );
    await click(".draft-chip .remove-attachment");
    await evaluate(`(async () => {
      const c=document.createElement("canvas"); c.width=160;c.height=120;
      const ctx=c.getContext("2d");ctx.fillStyle="#f6f0e5";ctx.fillRect(0,0,160,120);
      ctx.fillStyle="#2b3540";ctx.font="22px Georgia";ctx.fillText("2x + 6 = 14",15,52);ctx.fillText("2x = 8",15,85);
      const blob=await new Promise(r=>c.toBlob(r));
      const dt=new DataTransfer();dt.items.add(new File([blob],"作业.png",{type:"image/png"}));
      dt.items.add(new File(["已知条件 alpha=2"],"题干.txt",{type:"text/plain"}));
      dt.items.add(new File([${JSON.stringify(worksheetPDF())}],"扫描试卷.pdf",{type:"application/pdf"}));
      id("compose").dispatchEvent(new DragEvent("dragover",{dataTransfer:dt,bubbles:true,cancelable:true}));
      if(id("drop-layer").hidden) throw Error("Missing file drop feedback");
      id("compose").dispatchEvent(new DragEvent("drop",{dataTransfer:dt,bubbles:true,cancelable:true}));
    })()`);
    await wait("draftFiles.length===3", "Attachments were not imported");
    await set("#prompt", String.raw`**为什么** $\ce{H2O}$ 和 \(x^2\)？`);
    assert.ok(await evaluate("!id('toggle-preview') && !id('prompt').hidden"));
    await click("#send");
    await wait(
      "document.querySelectorAll('.message.assistant').length===2 && !pending",
      "Follow-up missing",
    );
    const last = JSON.parse(
      calls.filter((c) => c.path.endsWith("completions")).at(-1).body,
    );
    assert.equal(last.model, "fixture-chat");
    assert.equal(await evaluate("[...document.querySelectorAll('.message.user')].at(-1).querySelectorAll('.katex').length"), 2);
    assert.ok(last.messages[0].content.startsWith(exactPrompt + "\n附件规则："));
    assert.equal(
      last.messages.at(-1).content.filter((p) => p.type === "image_url").length,
      2,
    );
    assert(
      last.messages
        .at(-1)
        .content.some((p) => p.text?.includes("已知条件 alpha=2")),
    );
    await wait(
      "document.querySelectorAll('.message.user .file-chip').length===4 && document.querySelector('.message.assistant .katex')",
      "Message math or attachment missing",
    );
    assert(
      await evaluate(
        "document.querySelectorAll('.message.user .attachments img').length===2 && document.querySelectorAll('.message.user .format-icon').length===2 && !!document.querySelector('.message.user .attachments + .bubble')",
      ),
    );
    await wait("id('toast').hidden", "Saved notice did not clear");
    await screenshot("attachments");
    await click(".message.user .file-chip");
    await wait("id('file-view').open", "Attachment viewer not available");
    await click("#close-file");
    assert(last.messages[0].content.includes("先看符号"));
    assert(last.messages.some((m) => m.role === "assistant"));
    await click("#menu");
    await click("#new-chat");
    await click("#menu");
    await click(".history-link");
    // Conversations load from the database asynchronously after the click.
    await wait(
      "document.querySelectorAll('.message.assistant').length===2",
      "Reopened conversation did not show both replies",
    );
    await set("#prompt", "刚才那张图呢？");
    await click("#send");
    await wait(
      "!pending && document.querySelectorAll('.message.assistant').length===3",
      "Follow-up for upload missing",
    );
    const priorFileTurn = JSON.parse(
      calls.filter((c) => c.path.endsWith("completions")).at(-1).body,
    ).messages;
    assert.equal(
      priorFileTurn
        .find((m) => m.role === "user" && Array.isArray(m.content))
        ?.content.filter((p) => p.type === "image_url").length,
      2,
    );
    await set("#prompt", "延迟反馈");
    await click("#send");
    await click("#menu");
    await click("#new-chat");
    await delay(1800);
    assert.equal(
      await evaluate("document.querySelectorAll('.message').length"),
      0,
    );
    // The dwell ring is drawn into the preview frames (src/sensors/camera.rs), which
    // reach the page as image bytes only; pointing waking the voice input below shows
    // that the dwell works.
    await evaluate(`window.gestureEvents=[];
        window.__TAURI__.event.listen("tutor",({payload:e})=>{
          if(e.kind==="listening") window.gestureEvents.push(e.data.wake);
        })`);
    await click("#start-live");
    await wait(
      "id('toggle-camera').getAttribute('aria-pressed')==='true' && !id('camera-video').hidden && !id('live-note').disabled",
      "Live capture not ready",
    );
    const gestureIcon = () => evaluate("id('toggle-gesture').querySelector('path').getAttribute('d')");
    const pointing = await gestureIcon();
    await screenshot("live");
    await wait("id('toggle-gesture').getAttribute('aria-pressed')==='true' && id('status').textContent==='聆听中'", "Pointing did not wake the voice input");
    await wait(
      "id('status').textContent==='聆听中' && !id('listen-layer').hidden && id('compose-fields').inert",
      "Missing listening state",
    );
    await screenshot("listening");
    await wait("!pending && current.messages.some(m=>m.role==='assistant') && current.messages.some(m=>m.role==='user' && m.text==='测试语音' && m.attachments?.length===2)", "Gesture question did not produce a reply with the pointed page and crop");
    assert.deepEqual(await evaluate("gestureEvents"), ["gesture"]);
    await click("#toggle-gesture");
    assert.equal(await evaluate("id('toggle-gesture').getAttribute('aria-pressed')"), "false");
    const pointingOff = await gestureIcon();
    assert.notEqual(pointingOff, pointing);
    assert.equal(pointingOff, await evaluate("iconPaths['pointing-off']"));
    await screenshot("gesture-off");
    await click("#toggle-gesture");
    assert.equal(await gestureIcon(), pointing);
    await click("#toggle-gesture");
    await click("#toggle-mic");
    await wait(
      "!id('toggle-mic').disabled && id('live-note').disabled",
      "Microphone did not close",
    );
    assert.equal(
      await evaluate("id('toggle-camera').getAttribute('aria-pressed')"),
      "true",
    );
    await evaluate(
      'importFiles([new File(["现场材料"],"补充.txt",{type:"text/plain"})])',
    );
    assert.equal(await evaluate("id('toggle-tts').getAttribute('aria-pressed')"), "true");
    await click("#toggle-tts");
    const mutedRequests = speechRequests();
    await set("#prompt", "我指的这一行呢？");
    await click("#send");
    await wait(
      "document.querySelectorAll('.message.assistant').length===2 && !pending && current.messages.filter(m=>m.role==='user').at(-1)?.attachments?.some(a=>a.name.includes('局部'))",
      "Live text has no selected crop",
    );
    const vision = JSON.parse(
      calls.filter((c) => c.path.endsWith("completions")).at(-1).body,
    );
    assert.equal(speechRequests(), mutedRequests);
    assert.equal(await evaluate("player.sources.size"), 0);
    assert.equal(
      vision.messages.at(-1).content.filter((p) => p.type === "image_url")
        .length,
      2,
    );
    assert(
      vision.messages.at(-1).content.some((p) => p.text?.includes("现场材料")),
    );
    await wait(
      "id('messages').querySelectorAll('.file-chip').length===5",
      "Missing live attachments",
    );
    await click("#toggle-camera");
    await wait(
      "!id('toggle-camera').disabled && id('camera-video').hidden",
      "Camera did not close",
    );
    await click("#show-paper");
    await wait("!id('paper-demo').hidden", "Missing sample");
    await click("#toggle-tts");
    holdSpeech = true;
    await set("#prompt", "示例上是什么？");
    await click("#send");
    await wait("player.sources.size>0", "Spoken replies did not resume");
    await click("#toggle-tts");
    assert.equal(await evaluate("player.sources.size"), 0);
    await wait(
      "document.querySelectorAll('.message.assistant').length===3 && !pending",
      "No sample response",
    );
    await until(() => speechClosed, 3000, "Muting did not cancel the active speech stream");
    assert.equal(speechRequests(), mutedRequests + 1);
    assert.ok(await evaluate("current.messages.at(-1).text.endsWith('再看右边。')"));
    holdSpeech = false;
    assert(
      calls
        .filter((c) => c.path.endsWith("completions"))
        .at(-1)
        .body.includes("3(x + 2)"),
    );
    assert(idleRequestsContainModels(calls));
    await click("#toggle-mic");
    await wait("!id('live-note').disabled", "Microphone did not reopen");
    await click("#toggle-camera");
    await wait("!id('camera-video').hidden", "Camera did not reopen");
    await click("#end-live");
    await wait(
      "id('camera-panel').hidden && id('status').textContent===''",
      "Live session did not stop",
    );
    await evaluate("location.reload()");
    await wait(
      "Boolean(document.getElementById('menu')?.onclick)",
      "Reload failed",
    );
    assert.equal(await evaluate("id('toggle-tts').getAttribute('aria-pressed')"), "false");
    assert.equal(await evaluate("id('toggle-gesture').getAttribute('aria-pressed')"), "false");
    assert.equal(await gestureIcon(), pointingOff);
    await click("#menu");
    await wait("!!document.querySelector('.history-link')", "History did not load");
    await click(".history-link");
    await wait(
      "document.querySelectorAll('.message.assistant').length===3",
      "Replies lost after restart",
    );
    await wait(
      "id('messages').querySelectorAll('.file-chip').length===5",
      "Attachments lost after restart",
    );
    await click(".reply-actions md-icon-button");
    await click(".reply-actions md-menu-item");
    await wait(
      "id('timing-dialog').open && id('timing-values').textContent.includes('ms')",
      "Reply timing was not persisted",
    );
    const timings = await evaluate(
      "current.messages.filter(m=>m.role==='assistant').map(m=>m.timing)",
    );
    assert(
      timings.every(
        (row) => Number.isFinite(row.caption) && Number.isFinite(row.total),
      ),
    );
    assert.equal(
      await evaluate("id('timing-values').lastElementChild.textContent"),
      Math.round(timings[0].total) + " ms",
    );
    await screenshot("reply-timing");
    await click("#close-timing");
    await click("#menu");
    await click(".history-more");
    await click(".history-actions md-menu-item:first-child");
    await set("#name-value", "链式法则笔记");
    await click("#name-form [type=submit]");
    // Renaming and deleting are saved to the database asynchronously.
    await wait("current.title==='链式法则笔记'", "Conversation was not renamed");
    await click(".history-more");
    await click(".history-actions md-menu-item:last-child");
    await wait(
      "storedChats().length===1 && current.messages.length===0",
      "Conversation was not deleted",
    );
    await click("#profile");
    await click("[data-tab=chat]");
    assert.equal(
      await evaluate("id('config-prompt').value"),
      "每句话仅讲一个理由。",
    );
    await click("#close-settings");
    await wait("!id('settings').open", "Settings still open");
    for (const [kind, fileName] of [["motion", "速度时间图.png"], ["practice", "直角三角形练习.png"], ["practice", "Slope practice.png"]]) {
      if (fileName === "Slope practice.png") await evaluate("setLanguage('en')");
      await click("[data-example=" + kind + "]");
      await wait("!pending && current.messages.some(m=>m.role==='assistant')", "Missing illustrated example reply");
      assert.equal(await evaluate("current.messages[0].attachments[0].name"), fileName);
      const turn = JSON.parse(calls.filter((c) => c.path.endsWith("completions")).at(-1).body).messages.at(-1);
      assert.equal(turn.content.filter((p) => p.image_url?.url.startsWith("data:image/png;base64,")).length, 1);
      await click("#menu");
      await click("#new-chat");
    }
    console.log(
      "Workspace verified: chat, cancellation, persistence, all settings, three API routes, native device controls, and live text with ROI.",
    );
  } finally {
    for (const service of ["chat","asr","tts"])
      await evaluate("invoke('save_service_key'," + JSON.stringify({ service, url, key: "" }) + ")").catch(() => {});
    server.closeAllConnections();
    server.close();
  }
}
function idleRequestsContainModels(calls) {
  return (
    calls.some(
      (c) =>
        c.path.endsWith("transcriptions") && c.body.includes("fixture-asr"),
    ) &&
    calls.some(
      (c) => c.path.endsWith("speech") && JSON.parse(c.body).voice === "tide",
    )
  );
}

// Run on the Windows bench with real devices; leave the C920 selected.
export async function deviceChecks(evaluate, until) {
  const wait = (expr, label) => until(() => evaluate(expr), 35000, label);
  const click = (id) =>
    evaluate("document.getElementById(" + JSON.stringify(id) + ").click()");
  await evaluate("localStorage.clear();location.reload()");
  await wait(
    "Boolean(document.getElementById('start-live')?.onclick)",
    "New device test did not load",
  );
  await click("start-live");
  await wait(
    "!id('camera-video').hidden && !id('live-note').disabled",
    "Native devices did not open",
  );
  const first = await evaluate("id('camera-video').title");
  assert.match(first, /C920/);
  await click("toggle-mic");
  await wait(
    "id('live-note').disabled && !id('toggle-mic').disabled",
    "Microphone did not close",
  );
  async function changeCamera(pattern) {
    await click("menu");
    await click("profile");
    await wait(
      "!document.querySelector('[name=camera]').disabled && document.querySelector('[name=camera]').options.length>1",
      "Could not enumerate cameras",
    );
    const chosen = await evaluate(
      `(()=>{const s=document.querySelector("[name=camera]");const item=[...s.options].find(o=>o.value.includes(${JSON.stringify(pattern)}));if(!item)return null;s.value=item.value;id("save-settings").click();return item.value;})()`,
    );
    assert(chosen, "Camera missing: " + pattern);
    await click("close-settings");
    await wait(
      "id('camera-video').title===" +
        JSON.stringify(chosen) +
        " && !id('camera-video').hidden",
      "Could not switch to " + chosen,
    );
    return chosen;
  }
  const second = await changeCamera("USB2.0");
  await changeCamera("C920");
  await click("toggle-mic");
  await wait("!id('live-note').disabled", "Microphone did not reopen");
  await click("end-live");
  await wait(
    "id('camera-panel').hidden && id('status').textContent===''",
    "Devices did not stop",
  );
  console.log("Native device settings:", first, "→", second, "→", first);
}
