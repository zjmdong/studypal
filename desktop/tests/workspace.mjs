import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";

// This test profile is isolated from the student's data. Exercise all three
// user-configurable protocols locally, including the authenticated request bodies.
export async function workspaceChecks(evaluate, until, screenshot) {
  const calls = [];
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
    const reply = JSON.stringify({
      sentences: [{ display: "先看等号左边。", speech: "先看等号左边。" }],
    });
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
      "Boolean(document.getElementById('top-settings')?.onclick)",
      "Workspace did not reload",
    );
    await screenshot("home");
    await click("#top-settings");
    await wait(
      "document.querySelector('[name=camera]').options.length>1",
      "Actual cameras unavailable",
    );
    await set("[name=nickname]", "测试同学");
    await set("[name=theme]", "light");
    await set("[name=motion]", "reduce");
    await click("[data-tab=chat]");
    await set("[name=preferences]", "先看符号");
    await set("[name=tone]", "简洁直接");
    await click("[data-tab=voice]");
    await set("[name=voice]", "fixture-voice");
    await set("[name=rate]", "1.2");
    await set("[name=volume]", "40");
    await click("[name=speak]");
    await click("[data-tab=api]");
    for (const type of ["chat", "asr", "tts"]) {
      await set("#api-service", type);
      await set("#api-url", url);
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
      "!id('settings').open && document.documentElement.dataset.theme==='light'",
      "Preferences did not apply",
    );
    assert.equal(
      await evaluate("JSON.stringify(localStorage).includes('fixture-only')"),
      false,
    );
    await click("[data-prompt]");
    await wait(
      "document.querySelector('.message.assistant')?.textContent.includes('等号左边') && !pending",
      "Real text request did not reach conversation",
    );
    await set("#prompt", "为什么？");
    await click("#send");
    await wait(
      "document.querySelectorAll('.message.assistant').length===2 && !pending",
      "Follow-up missing",
    );
    const last = JSON.parse(
      calls.filter((c) => c.path.endsWith("completions")).at(-1).body,
    );
    assert.equal(last.model, "fixture-chat");
    assert(last.messages[0].content.includes("先看符号"));
    assert(last.messages.some((m) => m.role === "assistant"));
    await click("#menu");
    await click("#new-chat");
    await click("#menu");
    await click(".history-link");
    assert.equal(
      await evaluate("document.querySelectorAll('.message.assistant').length"),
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
    await click("#start-live");
    await wait(
      "id('toggle-camera').getAttribute('aria-pressed')==='true' && !id('camera-video').hidden && !id('live-note').disabled",
      "Live capture not ready",
    );
    await screenshot("live");
    await click("#toggle-mic");
    await wait(
      "!id('toggle-mic').disabled && id('live-note').disabled",
      "Microphone did not close",
    );
    assert.equal(
      await evaluate("id('toggle-camera').getAttribute('aria-pressed')"),
      "true",
    );
    await set("#prompt", "我指的这一行呢？");
    await click("#send");
    await wait(
      "document.querySelector('.message.assistant') && !pending && !id('selected-roi').hidden",
      "Live text has no selected crop",
    );
    const vision = JSON.parse(
      calls.filter((c) => c.path.endsWith("completions")).at(-1).body,
    );
    assert.equal(
      vision.messages.at(-1).content.filter((p) => p.type === "image_url")
        .length,
      2,
    );
    await click("#toggle-camera");
    await wait(
      "!id('toggle-camera').disabled && id('camera-video').hidden",
      "Camera did not close",
    );
    await click("#show-paper");
    await wait("!id('paper-demo').hidden", "Missing sample");
    await set("#prompt", "示例上是什么？");
    await click("#send");
    await wait(
      "document.querySelectorAll('.message.assistant').length===2 && !pending",
      "No sample response",
    );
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
      "id('camera-panel').hidden && id('status').textContent==='学习已结束'",
      "Live session did not stop",
    );
    await evaluate("location.reload()");
    await wait(
      "Boolean(document.getElementById('menu')?.onclick)",
      "Reload failed",
    );
    await click("#menu");
    await click(".history-link");
    assert.equal(
      await evaluate("document.querySelectorAll('.message.assistant').length"),
      2,
    );
    console.log(
      "Workspace verified: chat, cancellation, persistence, all settings, three API routes, native device controls, and live text with ROI.",
    );
  } finally {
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
      (c) =>
        c.path.endsWith("speech") &&
        JSON.parse(c.body).voice === "fixture-voice",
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
  const first = await evaluate("id('view-badge').title");
  assert.match(first, /C920/);
  await click("toggle-mic");
  await wait(
    "id('live-note').disabled && !id('toggle-mic').disabled",
    "Microphone did not close",
  );
  async function changeCamera(pattern) {
    await click("top-settings");
    await wait(
      "!document.querySelector('[name=camera]').disabled && document.querySelector('[name=camera]').options.length>1",
      "Could not enumerate cameras",
    );
    const chosen = await evaluate(
      `(()=>{const s=document.querySelector("[name=camera]");const item=[...s.options].find(o=>o.value.includes(${JSON.stringify(pattern)}));if(!item)return null;s.value=item.value;id("save-settings").click();return item.value;})()`,
    );
    assert(chosen, "Camera missing: " + pattern);
    await wait(
      "id('view-badge').title===" +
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
    "id('camera-panel').hidden && id('status').textContent==='学习已结束'",
    "Devices did not stop",
  );
  console.log("Native device settings:", first, "→", second, "→", first);
}
