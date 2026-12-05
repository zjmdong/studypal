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
  assert.ok(await evaluate("id('start-live').localName==='md-icon-button' && !id('start-live').textContent.trim() && !!id('start-live').getAttribute('aria-label')"));
  await cdp("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "no-preference" }],
  });
  const corner = await evaluate("(() => { const r=id('menu').getBoundingClientRect(); return Math.abs(r.left-r.top); })()");
  assert.ok(corner <= 1, "Sidebar button insets differ");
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
  async function pointerClick(rectExpression) {
    const position = await evaluate(
      "(()=>{const r=(" +
        rectExpression +
        ").getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()",
    );
    await cdp("Input.dispatchMouseEvent", {
      type: "mousePressed",
      ...position,
      button: "left",
      buttons: 1,
      clickCount: 1,
    });
    await cdp("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      ...position,
      button: "left",
      buttons: 0,
      clickCount: 1,
    });
  }
  await pointerClick("id('attach')");
  await wait(
    "id('attach-menu').open && id('attach-menu').shadowRoot.querySelector(':popover-open') !== null",
    "Attachment menu did not open above the composer",
  );
  await delay(280);
  await screenshot("attachment-menu");
  await evaluate("id('attach-menu').close()");
  await pointerClick("id('menu')");
  await wait("id('sidebar').opened", "Navigation drawer did not open");
  await delay(280);
  await screenshot("drawer");
  const gear = await evaluate("(() => { const r=id('profile').querySelector('[slot=end]').getBoundingClientRect(); return [r.left+r.width/2, r.top+r.height/2]; })()");
  await evaluate(`id('settings').addEventListener('open', () => requestAnimationFrame(() => {
    const dialog=id('settings').shadowRoot.querySelector('dialog');
    const frames=dialog.getAnimations()[0]?.effect.getKeyframes();
    if (frames) {
      const initial = new DOMMatrix(frames[0].transform);
      window.settingsEntrance=[innerWidth/2+initial.e,innerHeight/2+initial.f,initial.a];
    }
  }), {once:true})`);
  await pointerClick("id('profile')");
  await wait("id('settings').open", "Profile row did not open settings");
  const entrance = await wait("window.settingsEntrance", "No settings entrance animation");
  assert.ok(Math.hypot(entrance[0]-gear[0], entrance[1]-gear[1]) < 3 && entrance[2] < 0.1, "Settings did not expand from the gear");
  await wait("!id('settings').shadowRoot.querySelector('dialog').getAnimations().length", "Settings did not settle");
  const language =
    "document.querySelector('md-outlined-select[name=language]')";
  await pointerClick(language);
  await wait(language + ".open", "Language select did not expand");
  const inset = await evaluate(
    "(()=>{const field=" +
      language +
      ";return field.getBoundingClientRect().right-field.shadowRoot.querySelector('.trailing svg').getBoundingClientRect().right;})()",
  );
  assert(
    inset >= 12 && inset <= 28,
    "Unexpected dropdown arrow inset: " + inset,
  );
  await delay(280);
  await screenshot("language-menu");
  await pointerClick(language + ".querySelector('[value=en]')");
  await wait(
    "document.documentElement.lang==='en'",
    "Pointer selection did not change language",
  );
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
    await evaluate("document.querySelector('[data-example=algebra]').textContent.trim()"),
    "Try an example",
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
  await click("close-settings");
  await click("start-live");
  await wait(
    "!id('live-note').disabled && !id('camera-video').hidden",
    "Replay not ready",
  );
  assert(
    await evaluate(
      "id('live-note').localName==='md-icon-button' && !id('live-note').textContent.trim() && !!id('live-note').querySelector('svg')",
    ),
  );
  assert((await alignment("end-live")) < 1);
  await click("toggle-gesture");
  const bar = await evaluate(
    "(()=>{const r=id('pane-divider').getBoundingClientRect(); return {x:r.x+r.width/2,y:r.y+r.height/2,old:id('camera-panel').clientWidth};})()",
  );
  await cdp("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: bar.x,
    y: bar.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  await cdp("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: bar.x - 42,
    y: bar.y,
    buttons: 1,
  });
  await cdp("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: bar.x - 42,
    y: bar.y,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  assert((await evaluate("id('camera-panel').clientWidth")) < bar.old - 25);
  assert((await evaluate("loadLocal('cameraShare',null)")) > 0);
  const beforeKey = await evaluate("id('camera-panel').clientWidth");
  await evaluate("id('pane-divider').focus()");
  await cdp("Input.dispatchKeyEvent", {
    type: "keyDown",
    key: "ArrowRight",
    code: "ArrowRight",
    windowsVirtualKeyCode: 39,
  });
  await cdp("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "ArrowRight",
    code: "ArrowRight",
    windowsVirtualKeyCode: 39,
  });

  assert((await evaluate("id('camera-panel').clientWidth")) > beforeKey);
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
  // Older chats may have no timings. Adjacent replies must never share measurements.
  await evaluate(
    "current.messages.push({role:'assistant',text:'Earlier reply'},{role:'assistant',text:'Timed reply',timing:{caption:135,total:453}});renderMessages();",
  );
  for (const [index, expected] of [
    [0, "No timing was recorded"],
    [1, "453 ms"],
  ]) {
    const row = "document.querySelectorAll('.reply-actions')[" + index + "]";
    await evaluate(row + ".scrollIntoView({block:'center'})");
    await pointerClick(row + ".querySelector('md-icon-button')");
    await wait(
      row +
        ".querySelector('md-menu').shadowRoot.querySelector(':popover-open') !== null",
      "Reply menu is not visible",
    );
    await pointerClick(row + ".querySelector('md-menu-item')");
    await wait(
      "id('timing-dialog').open && id('timing-values').textContent.includes(" +
        JSON.stringify(expected) +
        ")",
      "Timing did not match the chosen reply",
    );
    await pointerClick("id('close-timing')");
    await wait("!id('timing-dialog').open", "Timing dialog did not close");
  }
  await pointerClick("id('menu')");
  await wait("id('sidebar').opened", "History drawer did not open");
  await delay(280);
  await pointerClick("document.querySelector('.history-more')");
  await wait(
    "document.querySelector('.history-actions').shadowRoot.querySelector(':popover-open') !== null",
    "History menu is not visible",
  );
  await screenshot("history-menu");
  await cdp("Input.dispatchKeyEvent", {
    type: "keyDown",
    key: "Escape",
    code: "Escape",
    windowsVirtualKeyCode: 27,
  });
  await cdp("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "Escape",
    code: "Escape",
    windowsVirtualKeyCode: 27,
  });
  assert(
    await evaluate(
      "id('sidebar').opened && !document.querySelector('.history-actions').open",
    ),
  );
  console.log(
    "Verified the brand halo, Material drawer and popover selection, language and motion settings, icon controls, draggable and keyboard-adjustable panes, and message scrolling.",
  );
}
