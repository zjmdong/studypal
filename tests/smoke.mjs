// Start the real Tauri WebView with generated sensor input and the real DeepSeek API.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { setTimeout as delay } from "node:timers/promises";
import { createServer } from "node:net";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { mkdir, writeFile, mkdtemp, readdir, readFile } from "node:fs/promises";
import { interfaceChecks } from "./interface.mjs";
import { trainingChecks, chineseTrainingChecks } from "./training.mjs";
import { settingsChecks } from "./settings.mjs";
import { updateChecks, updateFixtures } from "./updates.mjs";
import { providerChecks } from "./providers.mjs";
import { developerChecks } from "./developer.mjs";
import { historyChecks } from "./history.mjs";
import { stepChecks, thinkingChecks } from "./steps.mjs";
import { boardChecks } from "./boards.mjs";
import { usageChecks } from "./usage.mjs";
import { workspaceChecks, deviceChecks } from "./workspace.mjs";
import { once } from "node:events";

const root = fileURLToPath(new URL("../", import.meta.url));
const dir = resolve(root, "local-data/tutor-test");
const lang = process.argv[2] || "zh";
assert(
  [
    "zh",
    "en",
    "follow",
    "hardware",
    "training",
    "training-zh",
    "workspace",
    "developer",
    "history",
    "steps",
    "thinking",
    "usage",
    "boards",
    "interface",
    "text",
    "devices",
    "settings",
    "updates",
    "providers",
    "lab",
    "fps",
  ].includes(lang),
);
const socket = createServer().listen(0, "127.0.0.1");
await once(socket, "listening");
const port = socket.address().port;
await new Promise((resolve) => socket.close(resolve));
await mkdir(dir, { recursive: true });
const env = {
  ...process.env,
  STUDYPAL_TEST_DATA_DIR: await mkdtemp(resolve(dir, "test-conversations-")),
  STUDYPAL_UPDATE_ENDPOINT: process.env.STUDYPAL_UPDATE_ENDPOINT || "http://127.0.0.1:1/latest.json,http://127.0.0.1:2/latest.json",
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-address=127.0.0.1 --remote-debugging-port=${port}`,
  WEBVIEW2_USER_DATA_FOLDER: resolve(dir, "test-webview-" + lang),
};
if (["history", "developer", "steps", "thinking", "usage", "boards"].includes(lang))
  env.WEBVIEW2_USER_DATA_FOLDER = resolve(env.STUDYPAL_TEST_DATA_DIR, "webview");
const mirrors = lang === "updates" ? await updateFixtures(process.env.STUDYPAL_TEST_INSTALLER) : [];
if (mirrors.length) {
  env.STUDYPAL_UPDATE_ENDPOINT = mirrors.map(m => m.origin + "/latest.json").join(",");
  env.WEBVIEW2_USER_DATA_FOLDER = await mkdtemp(resolve(dir, "update-webview-"));
}
if (["settings", "workspace", "providers", "updates"].includes(lang)) env.DEEPSEEK_API_KEY = "fixture-only-deepseek-key";
if (!["hardware", "devices", "text", "fps", "developer", "steps", "thinking", "usage", "boards"].includes(lang))
  Object.assign(env, {
    STUDYPAL_TEST_WAV: resolve(
      dir,
      (["workspace", "interface", "lab", "updates"].includes(lang)
        ? "quiet"
        : lang === "follow"
          ? "zh"
          : lang) + ".wav",
    ),
    STUDYPAL_TEST_VIDEO: resolve(dir, "sheet.avi"),
    STUDYPAL_CAMERA_ROTATION: "0",
  });
if (lang === "training" || lang === "training-zh") {
  const folder = await mkdtemp(resolve(dir, "training-"));
  env.STUDYPAL_TEST_WAV = resolve(folder, "practice.wav");
  env.WEBVIEW2_USER_DATA_FOLDER = resolve(folder, "webview");
  delete env.DEEPSEEK_API_KEY;
}
if (lang === "follow")
  env.STUDYPAL_TEST_FOLLOW_WAV = resolve(dir, "follow.wav");
const executable = process.env.STUDYPAL_TEST_EXE || resolve(root, "target/debug/studypal.exe");
if (lang === "lab") env.STUDYPAL_TEST_CAPTURES = await mkdtemp(resolve(dir, "lab-captures-"));
const app = spawn(executable, lang === "lab" ? ["--cv-lab"] : [], {
  env,
  cwd: process.env.STUDYPAL_TEST_EXE ? dirname(executable) : root,
  windowsHide: true,
  stdio: "ignore",
});
const exited = once(app, "exit");
let ws,
  id = 0;
const waiters = new Map();
let chimes = 0;
async function cdp(method, params = {}) {
  const seq = ++id;
  const result = new Promise((resolve, reject) =>
    waiters.set(seq, { resolve, reject }),
  );
  ws.send(
    JSON.stringify({
      id: seq,
      method,
      params,
    }),
  );
  return result;
}
async function evaluate(expression) {
  const data = await cdp("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
    userGesture: true,
  });
  if (data.exceptionDetails)
    throw new Error(
      data.exceptionDetails.exception?.description ||
        data.exceptionDetails.text,
    );
  return data.result?.value;
}
async function until(fn, timeout, reason) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (app.exitCode !== null)
      throw new Error("StudyPal exited: " + app.exitCode);
    const value = await fn();
    if (value) return value;
    await delay(200);
  }
  throw new Error(reason);
}
try {
  const tab = await until(
    async () => {
      try {
        const tabs = await (
          await fetch(`http://127.0.0.1:${port}/json/list`)
        ).json();
        return tabs.find(
          (x) => x.type === "page" && x.url.includes("tauri.localhost"),
        );
      } catch {
        return null;
      }
    },
    20000,
    "WebView2 did not start",
  );
  ws = new WebSocket(tab.webSocketDebuggerUrl);
  await once(ws, "open");
  ws.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (
      msg.method === "WebAudio.audioNodeCreated" &&
      msg.params.node.nodeType === "Oscillator"
    )
      chimes++;
    const p = waiters.get(msg.id);
    if (p) {
      waiters.delete(msg.id);
      msg.error
        ? p.reject(new Error(msg.error.message))
        : p.resolve(msg.result);
    }
  };
  await until(
    () => evaluate(lang === "lab" ? "document.getElementById('left')?.naturalWidth" : "Boolean(document.getElementById('start-live')?.onclick)"),
    8000,
    "Desktop UI did not initialize",
  );
  const screenshot = async (name) => {
    const shot = await cdp("Page.captureScreenshot", { format: "png" });
    await writeFile(resolve(dir, lang + "-" + name + ".png"), Buffer.from(shot.data, "base64"));
  };
  if (lang === "lab") {
    const captures = env.STUDYPAL_TEST_CAPTURES;
    for (const mode of [0,1,2,3]) {
      await evaluate("select(" + mode + ")");
      await until(() => evaluate("!el('right').hidden && el('right').naturalWidth > 0"), 6000, "No processed frame");
    }
    await delay(2300);
    assert.equal((await readdir(captures)).length, 0);
    await evaluate("select(4)");
    const name = await until(async () => (await readdir(captures)).find(n => n.startsWith("capture-")), 10000, "No two-second capture");
    const metadata = JSON.parse(await readFile(resolve(captures,name,"coordinates.json")));
    assert.equal(metadata.roi_size_wh[0], metadata.roi_size_wh[1]);
    assert.equal(metadata.camera_corners_in_page_order.length, 4);
    for(const file of ["document.png","roi.png"]) assert.equal((await readFile(resolve(captures,name,file))).readUInt32BE(), 0x89504e47);
    await delay(2400);
    assert.equal((await readdir(captures)).length, 1);
    console.log("All five native CV panels and single auto-capture passed.");
  } else if (lang === "developer") {
    await developerChecks(evaluate, until, cdp, dir, env.STUDYPAL_TEST_DATA_DIR);
  } else if (lang === "training") {
    await trainingChecks(evaluate, until, dir, env.STUDYPAL_TEST_WAV, cdp);
  } else if (lang === "training-zh") {
    await chineseTrainingChecks(evaluate, until, dir, env.STUDYPAL_TEST_WAV);
  } else if (lang === "updates") {
    await updateChecks(evaluate, until, mirrors);
  } else if (lang === "history") {
    await historyChecks(evaluate, until);
  } else if (["steps", "thinking", "usage", "boards"].includes(lang)) {
    if (lang === "steps") await stepChecks(evaluate, until, cdp, screenshot);
    else if (lang === "boards") await boardChecks(evaluate, until, cdp, screenshot);
    else if (lang === "usage") await usageChecks(evaluate, until, cdp, screenshot);
    else await thinkingChecks(evaluate, until, screenshot);
  } else if (lang === "settings") {
    await settingsChecks(evaluate, until, cdp);
  } else if (lang === "providers") {
    await providerChecks(evaluate, until, screenshot);
  } else if (lang === "fps") {
    // The preview is a canvas: count the frames drawn on it. getContext returns the
    // page's own context, so wrapping its drawImage sees every frame.
    await evaluate(
      `window.cameraStarted=performance.now(); window.drawn=0;
      const ctx=id('camera-video').getContext('2d',{willReadFrequently:true}), draw=ctx.drawImage.bind(ctx);
      ctx.drawImage=(...a)=>{window.drawn++; window.firstFrameMs??=Math.round(performance.now()-cameraStarted); return draw(...a);};
      id('start-live').click()`,
    );
    await until(
      () => evaluate("!id('camera-video').hidden && 'live' in id('camera-video').dataset"),
      35000,
      "Camera unavailable",
    );
    const result = await evaluate(`(async () => {
      const first=window.drawn, start=performance.now();
      await new Promise(r=>setTimeout(r,6000));
      const count=window.drawn-first;
      return {fps:count*1000/(performance.now()-start), frames:count, camera:slots.camera.name};
    })()`);
    console.log(
      "WebView decoded preview",
      result,
      "click to first frame (ms)",
      await evaluate("firstFrameMs"),
    );
    // The preview is capped at 15 fps (PREVIEW_PERIOD in src/sensors/camera.rs); allow
    // for timing jitter, so a full-rate preview reads about 15 and never fails.
    if (result.fps < 13) throw Error("Slow preview: " + result.fps);
    await evaluate("id('end-live').click()");
  } else if (lang === "text") {
    await evaluate(
      `const box=document.getElementById("prompt");box.value="dv/dt 里的分母表示什么？";box.dispatchEvent(new Event("input"));document.getElementById("send").click();`,
    );
    const reply = await until(
      () =>
        evaluate(
          "!pending && document.querySelector('.message.assistant .bubble')?.textContent",
        ),
      40000,
      "No real text answer",
    );
    assert.match(reply, /时间|time|变量/i);
    assert.equal(await evaluate("id('camera-panel').hidden"), true);
    console.log("DeepSeek text-only response:", reply);
    await evaluate(
      "id('menu').click();id('profile').click();document.querySelector('[data-tab=api]').click()",
    );
    await evaluate(
      "id('close-settings').click(); id('menu').click(); id('profile').click()",
    );
    const deviceMs = await evaluate(
      "performance.mark('devices-start');settings.populateDevices().then(()=>Math.round(performance.measure('devices','devices-start').duration))",
    );
    console.log("Manual hardware device refresh", deviceMs, "ms");
    await evaluate("document.querySelector('[data-tab=api]').click()");
    for (const type of ["chat", "asr", "tts"]) {
      await evaluate(
        `id("api-service").value=${JSON.stringify(type)};id("api-service").dispatchEvent(new Event("change"));id("check-api").click()`,
      );
      const status = await until(
        () =>
          evaluate(
            "id('api-feedback').textContent !== '正在连接…' && id('api-feedback').textContent",
          ),
        60000,
        "DeepSeek connection check timed out",
      );
      assert.match(status, /连接成功/);
    }
    await evaluate(
      "id('close-settings').click();id('menu').click();id('new-chat').click()",
    );
    await evaluate(`(async()=>{
      const c=document.createElement('canvas'); c.width=420;c.height=160;
      const ctx=c.getContext('2d'); ctx.fillStyle='white';ctx.fillRect(0,0,420,160);
      ctx.strokeStyle='blue';ctx.lineWidth=4;ctx.strokeRect(10,10,400,140);
      ctx.fillStyle='black';ctx.font='72px Arial';ctx.fillText('3842',100,105);
      await importFiles([new File([await new Promise(r=>c.toBlob(r))],'练习卡.png',{type:'image/png'})]);
      id('prompt').value='蓝色框里的四位数字是什么？'; id('prompt').dispatchEvent(new Event('input'));id('send').click();
    })()`);
    const readback = await until(
      () =>
        evaluate(
          "!pending && current.messages.find(m=>m.role==='assistant')?.text",
        ),
      40000,
      "Image answer missing",
    );
    assert.match(readback, /3842|3[，、, ]?8[，、, ]?4[，、, ]?2|三八四二/);
    console.log("DeepSeek read the generated four-digit image.");
    console.log("DeepSeek chat, ASR and TTS connection checks passed.");
  } else if (lang === "devices") {
    await deviceChecks(evaluate, until);
  } else if (lang === "interface") {
    await interfaceChecks(evaluate, until, cdp, async (name, clip) => {
      const shot = await cdp("Page.captureScreenshot", {
        format: "png",
        ...(clip ? { clip } : {}),
      });
      await writeFile(
        resolve(dir, "interface-" + name + ".png"),
        Buffer.from(shot.data, "base64"),
      );
    });
  } else if (lang === "workspace") {
    await workspaceChecks(
      evaluate,
      until,
      async (name) => {
        const shot = await cdp("Page.captureScreenshot", { format: "png" });
        await writeFile(
          resolve(dir, "workspace-" + name + ".png"),
          Buffer.from(shot.data, "base64"),
        );
      },
      async () => {
        const { x, y } = await evaluate(
          "(() => {const r=id('compose').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()",
        );
        const data = {
          items: [],
          files: [resolve(dir, "workspace-home.png")],
          dragOperationsMask: 1,
        };
        for (const type of ["dragEnter", "dragOver", "drop"])
          await cdp("Input.dispatchDragEvent", { type, x, y, data });
      },
    );
  } else {
    await cdp("WebAudio.enable");
    // These fixtures explicitly exercise the spoken wake words while a stationary hand is on screen.
    if (["zh", "en", "follow"].includes(lang)) await evaluate("gestureWake=false");
    // Follow-up listening is opt-in.
    if (lang === "follow") await evaluate("prefs.followUp=true");
    await evaluate(`window.observed={};window.__TAURI__.event.listen("tutor",({payload:e})=>{
    const o=window.observed;
    if(e.kind==="listening"){o.wake=e.data.wake;(o.wakes||=[]).push(e.data.wake);}
    if(e.kind==="meter" && !id("listen-layer").hidden && id("compose-fields").inert && id("status").textContent==="聆听中"){
      o.wavePeak=Math.max(o.wavePeak||0,...composerMotion.history);
      o.voicedBars=composerMotion.history.filter(v=>v>0.13).length;
    }
    if(e.kind==="audio")o.audioBytes=(o.audioBytes||0)+atob(e.data.data).length;
    if(e.kind==="transcript")o.asrMs=e.data.ms;
    if(e.kind==="scene"){o.page=!!e.data.page;o.roi=!!e.data.roi;}
    if(["error","fatal"].includes(e.kind))o.error=e.data.message;
    if(e.kind==="complete")o.completed=(o.completed||0)+1;
  }).then(()=>document.getElementById("start-live").click())`);
    const device = await until(
      async () => {
        const v = await evaluate(
          // Preview frames reach the page as raw bytes, not as a "preview" event: a frame
          // drawn on the preview canvas (it then carries data-live) shows the camera works.
          "({error:observed.error,cam:document.getElementById('camera-video').title,microphone:document.getElementById('mic-state').textContent,ready:!document.getElementById('live-note').disabled && 'live' in document.getElementById('camera-video').dataset})",
        );
        if (v.error) throw new Error(v.error);
        return v.ready ? v : null;
      },
      25000,
      "Sensors did not become ready",
    );
    console.log("Input", device.cam, device.microphone);
    let playback;
    if (lang === "hardware") {
      // Play the source through the actual default speaker, so only the actual mic can trigger the turn.
      playback = spawn(
        "powershell.exe",
        [
          // Bypass applies to this one process only, so it runs where scripts are disabled.
          "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", resolve(root, "tests/play-fixture.ps1"),
          resolve(dir, "zh.wav"),
        ],
        { windowsHide: true, stdio: "inherit" },
      );
    }
    let lastStatus = "",
      capturedWave = false;
    const result = await until(
      async () => {
        const v = await evaluate(
          "({...observed,status:document.getElementById('status').textContent,transcript:[...document.querySelectorAll('.message.user .bubble')].at(-1)?.textContent,reply:[...document.querySelectorAll('.message.assistant .bubble')].at(-1)?.textContent,timing:current.messages.findLast(m=>m.role===\'assistant\')?.timing})",
        );
        if (v.error) throw new Error(v.error);
        if (
          !capturedWave &&
          lang !== "hardware" &&
          v.status === "聆听中" &&
          v.voicedBars >= 16
        ) {
          const shot = await cdp("Page.captureScreenshot", { format: "png" });
          await writeFile(
            resolve(dir, "workspace-waveform.png"),
            Buffer.from(shot.data, "base64"),
          );
          capturedWave = true;
        }
        if (v.status !== lastStatus) {
          console.log(v.status);
          lastStatus = v.status;
        }
        // After the answer the status offers a follow-up only when follow-up listening
        // is on (just "follow" turns it on); otherwise it invites the next question.
        return v.completed === (lang === "follow" ? 2 : 1) &&
          (lang === "follow" ? v.status.includes("追问") : v.status === "可以继续输入问题")
          ? v
          : null;
      },
      80000,
      "No completed spoken turn; last status is logged above",
    );
    assert.equal(
      chimes,
      1,
      "Exactly one audible keyword feedback tone expected",
    );
    assert(
      result.wavePeak > 0.05,
      "Listening overlay never displayed microphone activity",
    );
    assert.equal(result.wake, ["hardware", "zh"].includes(lang) ? "zh" : lang);
    if (lang === "follow") {
      assert.deepEqual(result.wakes, ["zh", "follow"]);
      assert.match(result.transcript, /结果/);
      assert.match(result.reply, /[4四]/);
    }
    assert(
      result.audioBytes > 1000 &&
        result.transcript &&
        result.reply &&
        Number.isFinite(result.timing?.voice),
    );
    if (lang !== "hardware")
      assert(result.page && result.roi, "Missing pointed page or crop");
    console.log(JSON.stringify(result));
    await evaluate('document.getElementById("end-live").click()');
    await until(
      () => evaluate('document.getElementById("camera-panel").hidden'),
      7000,
      "Could not stop the session",
    );
  }
} catch (err) {
  if (["devices", "fps"].includes(lang) && ws?.readyState === 1) {
    console.error("Device status", await evaluate("({camera:slots.camera,microphone:slots.mic,status:id('status').textContent})").catch(() => null));
  }
  throw err;
} finally {
  for (const mirror of mirrors) await mirror.stop();
  if (ws?.readyState === 1) {
    ws.send(JSON.stringify({ id: ++id, method: "Page.close" }));
    ws.close();
  }
  if (app.exitCode === null) await Promise.race([exited, delay(1800)]);
  if (app.exitCode === null) app.kill();
}
