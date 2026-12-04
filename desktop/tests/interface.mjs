import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";

// Runs against an isolated WebView profile. All microphone and camera input is replayed.
export async function interfaceChecks(evaluate, until, cdp, screenshot) {
  const click = (id) =>
    evaluate("document.getElementById(" + JSON.stringify(id) + ").click()");
  const change = (name, value) =>
    evaluate(
      "(()=>{const e=document.querySelector('[name=" +
        name +
        "]');e.value=" +
        JSON.stringify(value) +
        ";e.dispatchEvent(new Event('change',{bubbles:true}));})()",
    );
  const wait = (expr, label) => until(() => evaluate(expr), 25000, label);
  const settings = async () => {
    await click("menu");
    await click("profile");
  };
  const alignment = (id) =>
    evaluate(
      "(()=>{const el=id(" +
        JSON.stringify(id) +
        ");const rect=s=>el.querySelector(s).getBoundingClientRect();const mid=r=>r.y+r.height/2;return Math.abs(mid(rect('svg'))-mid(rect('span')));})()",
    );
  await evaluate("localStorage.clear(); location.reload()");
  await wait(
    "document.getElementById('profile')?.onclick && composerMotion.image",
    "Interface did not initialize",
  );
  assert.equal(await evaluate("document.title"), "StudyPal");
  assert((await alignment("start-live")) < 1);
  await cdp("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "no-preference" }],
  });
  await screenshot("home-zh");
  const clip = await evaluate(
    "(()=>{const r=id('compose').getBoundingClientRect();return {x:Math.floor(r.x)-30,y:Math.floor(r.y)-30,width:Math.ceil(r.width)+60,height:Math.ceil(r.height)+60,scale:1};})()",
  );
  // Observe the brightest point on the real raster. Include the old 4.6 s idle cutoff.
  const edges = new Set(),
    start = Date.now();
  const capture = !!process.env.STUDYPAL_CAPTURE_MOTION;
  const frames = capture ? 148 : 32;
  for (let i = 0; i < frames; i++) {
    await delay(Math.max(0, start + i * (capture ? 50 : 255) - Date.now()));
    edges.add(
      await evaluate(`(()=>{const c=id('edge-light'),ctx=c.getContext('2d'),p=ctx.getImageData(0,0,c.width,c.height).data;
      let best=0,idx=0; for(let i=3;i<p.length;i+=4){if(p[i]>best){best=p[i];idx=(i-3)/4;}}
      const x=(idx%c.width)/c.width, y=Math.floor(idx/c.width)/c.height;
      return (y<0.5?'top':'bottom')+(x<0.5?'Left':'Right');})()`),
    );
    if (capture) await screenshot("orbit-" + String(i).padStart(3, "0"), clip);
  }
  assert.equal(
    edges.size,
    4,
    "The light did not travel around all four quarters of the composer",
  );
  await settings();
  await change("language", "en");
  assert.equal(await evaluate("document.documentElement.lang"), "en");
  assert.equal(
    await evaluate("id('save-settings').textContent.trim()"),
    "Save settings",
  );
  assert.equal(
    await evaluate("id('prompt').placeholder"),
    "Which step are you stuck on?",
  );
  await delay(350);
  await screenshot("settings-en");
  await click("cancel-settings");
  await wait(
    "document.documentElement.lang==='zh-CN'",
    "Cancel did not restore Chinese",
  );
  await settings();
  await change("language", "en");
  await change("motion", "reduce");
  await click("save-settings");
  await evaluate("location.reload()");
  await wait(
    "document.getElementById('profile')?.onclick && document.documentElement.lang==='en' && composerMotion.image",
    "Language did not persist",
  );
  const still = await evaluate("id('edge-light').toDataURL()");
  await delay(350);
  assert.equal(await evaluate("id('edge-light').toDataURL()"), still);
  assert.equal(
    await evaluate("document.querySelector('[data-prompt]').dataset.prompt"),
    "Can you help me expand 3(x + 2) = 15?",
  );
  await screenshot("home-en");
  await cdp("Emulation.setDeviceMetricsOverride", {
    width: 760,
    height: 570,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await settings();
  await change("theme", "light");
  await click("save-settings");
  await wait(
    "document.documentElement.dataset.theme==='light'",
    "Light theme unavailable",
  );
  await click("start-live");
  await wait(
    "!id('live-note').disabled && !id('camera-video').hidden",
    "Replay not ready",
  );
  assert((await alignment("live-note")) < 1);
  const bounds = await evaluate(
    "(()=>{const rect=s=>id(s).getBoundingClientRect();return {width:document.documentElement.scrollWidth,viewport:innerWidth,prompt:rect('prompt').width,composeRight:rect('compose').right,sendRight:rect('send').right};})()",
  );
  assert(
    bounds.width === bounds.viewport &&
      bounds.prompt > 40 &&
      bounds.sendRight < bounds.composeRight,
  );
  await delay(350);
  await screenshot("compact-live-en");
  assert(
    (
      await evaluate("document.querySelector('.live-intro').textContent")
    ).includes("Hey Pal"),
  );
  await click("live-note");
  await wait(
    "id('status').textContent==='Listening' && !id('listen-layer').hidden",
    "English listening state missing",
  );
  await click("end-live");
  await wait("id('camera-panel').hidden", "Could not end session");
  assert(
    (
      await evaluate("document.querySelector('.session-event').textContent")
    ).startsWith("Study session ended"),
  );
  // User-authored content stays verbatim, even when it matches a translated label.
  await evaluate(
    "current.messages.push(...Array.from({length:35},()=>({role:'user',text:'对话记录'}))); persist(); layout();renderMessages();id('messages').focus();",
  );
  const scroll = await evaluate(
    "({before:id('messages').scrollTop,width:getComputedStyle(id('messages')).scrollbarWidth})",
  );
  assert.equal(scroll.width, "none");
  assert(scroll.before > 0);
  await cdp("Input.dispatchKeyEvent", {
    type: "rawKeyDown",
    key: "Home",
    code: "Home",
    windowsVirtualKeyCode: 36,
  });
  await cdp("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "Home",
    code: "Home",
    windowsVirtualKeyCode: 36,
  });
  await wait(
    "id('messages').scrollTop===0",
    "Chat history could not be scrolled from the keyboard",
  );
  assert.equal(
    await evaluate(
      "document.querySelector('.message.user .bubble').textContent.trim()",
    ),
    "对话记录",
  );
  console.log(
    "Verified a full idle orbit, reduced motion, both centered action icons, English/Chinese save and cancel, live states, and keyboard scrolling.",
  );
}
