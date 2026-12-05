import assert from "node:assert/strict";
import { copyFile, readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";

// Join offline PCM fixtures into one microphone stream. The native worker has
// to find each boundary, reject wrong words and reach the fifth sample unaided.
async function sequence(dir, replay, names) {
  const chunks = [];
  for (const name of names) {
    const wav = await readFile(resolve(dir, name + ".wav"));
    let p = 12;
    while (p + 8 <= wav.length && wav.toString("ascii", p, p + 4) !== "data") {
      const size = wav.readUInt32LE(p + 4);
      p += 8 + size + size % 2;
    }
    assert.ok(p + 8 <= wav.length, "Missing PCM data");
    chunks.push(wav.subarray(p + 8, p + 8 + wav.readUInt32LE(p + 4)), Buffer.alloc(32000));
  }
  const data = Buffer.concat(chunks);
  const header = Buffer.alloc(44);
  header.write("RIFF"); header.writeUInt32LE(36 + data.length, 4); header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16); header.writeUInt16LE(1, 20); header.writeUInt16LE(1, 22);
  header.writeUInt32LE(16000, 24); header.writeUInt32LE(32000, 28);
  header.writeUInt16LE(2, 32); header.writeUInt16LE(16, 34);
  header.write("data", 36); header.writeUInt32LE(data.length, 40);
  await writeFile(replay, Buffer.concat([header, data]));
}

export async function trainingChecks(evaluate, until, dir, replay, cdp) {
  const fixture = (name) => copyFile(resolve(dir, name + ".wav"), replay);
  const wait = (expression, ms = 12000) => until(() => evaluate(expression), ms, expression);
  const open = async () => {
    await wait("id('settings').open && !id('open-wake-training').disabled");
    await evaluate("id('open-wake-training').click()");
    try {
      await wait("id('wake-dialog').open && !id('settings').open && id('train-guide').textContent === '请说出这个词'");
    } catch (error) {
      console.error("Training state", await evaluate("({settings:id('settings').open,training:id('wake-dialog').open,word:id('train-word').textContent,step:id('train-step').textContent,guide:id('train-guide').textContent})"));
      throw error;
    }
  };
  const returned = () => wait("id('settings').open && !id('wake-dialog').open && !settings.training.active && settings.section === 'voice'");
  const screenshot = async (name) => {
    const result = await cdp("Page.captureScreenshot", {format: "png"});
    await writeFile(resolve(dirname(replay), name + ".png"), Buffer.from(result.data, "base64"));
  };
  await evaluate("settings.open('voice'); settings.controls.customWake.value='Hello Friend'; settings.controls.preferences.value='draft'");
  await fixture("quiet");
  await open();
  assert.equal(await evaluate("id('train-phrase').value"), "Hello Friend");
  assert.ok(await evaluate("getComputedStyle(id('train-word')).fontSize === getComputedStyle(document.querySelector('.welcome h1')).fontSize"), "Wake phrase must use the welcome headline size");
  assert.equal(await evaluate("id('train-upcoming').childElementCount"), 4);
  await screenshot("training");
  await evaluate("settings.open('general')");
  assert.equal(await evaluate("id('settings').open"), false);
  const sizes = await evaluate("(() => { const el=id('wake-dialog').shadowRoot.querySelector('.scroller'); return el ? [el.clientHeight, el.scrollHeight] : null; })()");
  if (sizes) assert.ok(sizes[1] <= sizes[0] + 1, "Unnecessary scrollbar in wake training");
  // Switch the word during capture, then back out with a partial Chinese profile.
  await fixture("zh");
  await evaluate("id('train-phrase').value='小派'; id('train-phrase').dispatchEvent(new Event('change'))");
  await wait("id('train-word').textContent==='小派' && id('train-step').textContent==='2 / 5'");
  await evaluate("id('train-back').click()");
  await returned();
  assert.equal(await evaluate("settings.controls.preferences.value"), "draft");
  assert.deepEqual(await evaluate("settings.wakeProfiles"), []);
  await sequence(dir, replay, ["quiet","train-0","train-1","train-2","train-3","quiet","train-4"]);
  await open();
  await wait("id('train-guide').textContent.includes('未能确认')");
  for (const step of [2,3,4,5]) {
    await wait("id('train-step').textContent === '" + step + " / 5'");
  }
  await wait("id('train-guide').textContent.includes('未能确认')");
  assert.deepEqual(await evaluate("settings.wakeProfiles"), []);
  await returned();
  assert.equal(await evaluate("id('wake-profiles').childElementCount"), 1);
  await evaluate("id('save-settings').click()");
  await wait("prefs.wakeProfiles?.length === 1");
  const profile = await evaluate("readPrefs().wakeProfiles[0]");
  assert.equal(profile.phrase, "Hello Friend");
  assert.equal(profile.microphone, "practice.wav");
  assert.ok([0, 1, 2].includes(profile.level));
  assert.deepEqual(Object.keys(profile).sort(), ["level", "microphone", "phrase"]);
  await evaluate("id('close-settings').click()");
  await wait("!id('settings').open");
  await evaluate("location.reload()");
  await wait("typeof prefs !== 'undefined' && document.getElementById('start-live')?.onclick && prefs.customWake === 'Hello Friend'");
  assert.deepEqual(await evaluate("prefs.wakeProfiles[0]"), profile);

  // The installed app must recognize the third phrase through its live sensor
  // process as well, before any question is submitted to a cloud provider.
  await fixture("train-4");
  await evaluate("window.trainingEvents=[]; void listen('tutor', (e)=>window.trainingEvents.push([e.payload.kind,e.payload.data.wake])); id('start-live').click()");
  await wait("window.trainingEvents.some(([kind,w])=>kind==='listening' && w==='custom')", 16000);
  await fixture("quiet");
  await evaluate("settings.open('voice')");
  await open();
  await cdp("Input.dispatchKeyEvent", {type:"keyDown", key:"Escape", code:"Escape", windowsVirtualKeyCode:27});
  await cdp("Input.dispatchKeyEvent", {type:"keyUp", key:"Escape", code:"Escape", windowsVirtualKeyCode:27});
  await returned();
  await evaluate("id('wake-profiles').querySelector('md-text-button').click()");
  await evaluate("id('save-settings').click()");
  await wait("readPrefs().wakeProfiles.length === 0");
  await evaluate("id('close-settings').click(); endStudy(false)");
  await wait("!id('settings').open");
  await evaluate("settings.open('voice'); settings.controls.language.value='en'; settings.controls.language.onchange(); document.documentElement.dataset.theme='light'");
  await cdp("Emulation.setDeviceMetricsOverride", {width: 760, height: 570, deviceScaleFactor: 1, mobile: false});
  await evaluate("id('open-wake-training').click()");
  await wait("id('train-guide').textContent==='Say this phrase'");
  await screenshot("training-compact-en");
  // Reload while the recorder is still waiting. The replacement WebView must
  // be able to acquire the microphone without the old task retaining it.
  await evaluate("location.reload()");
  await wait("Boolean(document.getElementById('start-live')?.onclick)");
  await evaluate("settings.open('voice')");
  await open();
  await evaluate("id('train-back').click()");
  await returned();
  console.log("Automatic five-sample recording, phrase switching, retries, modal handoff, draft restoration and live wake passed.", profile);
}
