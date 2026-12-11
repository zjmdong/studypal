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

// Buffered audio can move the recorder on before the next WebView poll. Keep
// the rendered messages so the test can verify even brief retry feedback.
function observeTraining(evaluate) {
  return evaluate(`window.trainingProgress=[];
    const render=settings.training.render.bind(settings.training);
    settings.training.render=(step,phase,message)=>{
      render(step,phase,message);
      window.trainingProgress.push([step,id('train-guide').textContent,settings.wakeProfiles.length]);
    }; void 0`);
}

export async function trainingChecks(evaluate, until, dir, replay, cdp) {
  const fixture = (name) => copyFile(resolve(dir, name + ".wav"), replay);
  const wait = (expression, ms = 12000) => until(() => evaluate(expression), ms, expression);
  const open = async () => {
    await wait("id('settings').open && !id('open-wake-training').disabled");
    // With saved profiles the button asks to retrain first; that path is checked below.
    await evaluate("settings.training.open()");
    try {
      await wait("id('wake-dialog').open && !id('settings').open && id('train-step').textContent==='1 / 5' && ['请说出这个词','听到了，正在录入…','未能确认唤醒词，请自然地再说一次。','还没听到你，请靠近麦克风说出唤醒词。'].includes(id('train-guide').textContent)");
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
  // Typing fires input, which also dims the fixed default words.
  await evaluate("settings.open('voice'); settings.controls.customWake.value='Hello Friend'; settings.controls.customWake.dispatchEvent(new Event('input')); settings.controls.preferences.value='draft'");
  await fixture("quiet");
  await open();
  assert.equal(await evaluate("id('train-phrase').value"), "Hello Friend");
  // A custom wake word replaces the defaults, so it is the only one to train.
  assert.equal(await evaluate("id('train-phrase').options.length"), 1);
  assert.ok(await evaluate("getComputedStyle(id('train-word')).fontSize === getComputedStyle(document.querySelector('.welcome h1')).fontSize"), "Wake phrase must use the welcome headline size");
  assert.equal(await evaluate("id('train-upcoming').childElementCount"), 4);
  await screenshot("training");
  await evaluate("settings.open('general')");
  assert.equal(await evaluate("id('settings').open"), false);
  const sizes = await evaluate("(() => { const el=id('wake-dialog').shadowRoot.querySelector('.scroller'); return el ? [el.clientHeight, el.scrollHeight] : null; })()");
  if (sizes) assert.ok(sizes[1] <= sizes[0] + 1, "Unnecessary scrollbar in wake training");
  await evaluate("id('train-back').click()");
  await returned();
  assert.equal(await evaluate("[...document.querySelectorAll('.fixed-wake')].every((f)=>f.readOnly && f.classList.contains('inactive'))"), true);
  // Without a custom word both defaults can be trained. Switch the word during
  // capture, then back out with a partial Chinese profile.
  await evaluate("settings.controls.customWake.value=''; settings.controls.customWake.dispatchEvent(new Event('input'))");
  assert.equal(await evaluate("[...document.querySelectorAll('.fixed-wake')].some((f)=>f.classList.contains('inactive'))"), false);
  await open();
  await fixture("zh");
  await evaluate("const s=id('train-phrase'); s.value='Hey Pal'; s.dispatchEvent(new Event('change')); s.value='小派'; s.dispatchEvent(new Event('change'))");
  await wait("id('train-word').textContent==='小派' && id('train-step').textContent==='2 / 5'");
  await evaluate("id('train-back').click()");
  await returned();
  assert.equal(await evaluate("settings.controls.preferences.value"), "draft");
  assert.deepEqual(await evaluate("settings.wakeProfiles"), []);
  await evaluate("settings.controls.customWake.value='Hello Friend'; settings.controls.customWake.dispatchEvent(new Event('input'))");
  await sequence(dir, replay, ["quiet","train-0","train-1","train-2","train-3","quiet","train-4"]);
  await observeTraining(evaluate);
  await open();
  try {
    await wait("window.trainingProgress.some(([step,guide])=>step===1 && guide.includes('未能确认'))", 18000);
    for (const step of [2,3,4,5])
      await wait("window.trainingProgress.some(([n])=>n===" + step + ")");
    await wait("window.trainingProgress.some(([step,guide,profiles])=>step===5 && guide.includes('未能确认') && !profiles)", 25000);
    await returned();
  } catch (err) {
    console.error("Custom training progress", await evaluate("window.trainingProgress"));
    throw err;
  }
  assert.equal(await evaluate("id('open-wake-training').textContent"), "重新训练唤醒词");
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
  await evaluate("window.trainingEvents=[]; void listen('tutor', (e)=>window.trainingEvents.push([e.payload.kind,e.payload.data.wake])); gestureWake=false; id('start-live').click()");
  await wait("window.trainingEvents.some(([kind,w])=>kind==='listening' && w==='custom')", 16000);
  await fixture("quiet");
  await evaluate("settings.open('voice')");
  await open();
  await cdp("Input.dispatchKeyEvent", {type:"keyDown", key:"Escape", code:"Escape", windowsVirtualKeyCode:27});
  await cdp("Input.dispatchKeyEvent", {type:"keyUp", key:"Escape", code:"Escape", windowsVirtualKeyCode:27});
  await returned();
  assert.equal(await evaluate("id('wake-training-note').textContent"), "已训练的唤醒词：Hello Friend");
  // Retraining asks first, clears every profile, then opens the training view.
  await evaluate("id('open-wake-training').click()");
  await wait("id('ask-dialog').open");
  await evaluate("id('ask-ok').click()");
  await wait("id('wake-dialog').open && settings.wakeProfiles.length === 0");
  await evaluate("id('train-back').click()");
  await returned();
  await evaluate("id('save-settings').click()");
  await wait("readPrefs().wakeProfiles.length === 0");
  await evaluate("id('close-settings').click(); endStudy(false)");
  await wait("!id('settings').open");
  await evaluate("settings.open('voice'); settings.controls.language.value='en'; settings.controls.language.onchange(); document.documentElement.dataset.theme='light'");
  await cdp("Emulation.setDeviceMetricsOverride", {width: 760, height: 570, deviceScaleFactor: 1, mobile: false});
  await evaluate("id('open-wake-training').click()");
  await wait("['Say this phrase','Listening to your phrase…','No speech heard yet. Move closer to your microphone and say the phrase.'].includes(id('train-guide').textContent)");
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

// A steady desk fan starts after four quiet samples and continues through the
// wrong phrase, the final correct phrase and the following pause.
export async function chineseTrainingChecks(evaluate, until, dir, replay) {
  const wait = (expression, timeout = 15000) => until(() => evaluate(expression), timeout, expression);
  await sequence(dir, replay, ["train-zh-0", "train-zh-1", "train-zh-2", "train-zh-3"]);
  const clean = await readFile(replay);
  await sequence(dir, replay, ["quiet", "train-zh-4"]);
  const tail = Buffer.concat([Buffer.alloc(32000 * 7), (await readFile(replay)).subarray(44), Buffer.alloc(32000 * 8)]);
  for (let i = 0; i < tail.length; i += 2) {
    const hum = Math.round(450 * Math.sin(2 * Math.PI * 120 * i / 32000));
    tail.writeInt16LE(Math.max(-32768, Math.min(32767, tail.readInt16LE(i) + hum)), i);
  }
  const wav = Buffer.concat([clean, tail]);
  wav.writeUInt32LE(wav.length - 8, 4);
  wav.writeUInt32LE(wav.length - 44, 40);
  await writeFile(replay, wav);
  await observeTraining(evaluate);
  await evaluate("settings.open('voice'); id('open-wake-training').click()");
  await wait("id('train-phrase').value === '小派' && id('train-step').textContent === '5 / 5'", 30000);
  console.log("Reached the fifth Chinese sample");
  try {
    await wait("window.trainingProgress.some(([step,guide])=>step===5 && guide.includes('还没听到你'))");
    await wait("window.trainingProgress.some(([step,guide,profiles])=>step===5 && guide.includes('未能确认') && !profiles)", 30000);
    await wait("id('settings').open && !settings.training.active && settings.wakeProfiles.length === 1", 30000);
  } catch (err) {
    console.error("Chinese training progress", await evaluate("window.trainingProgress.slice(-14)"));
    throw err;
  }
  await evaluate("id('save-settings').click()");
  await wait("readPrefs().wakeProfiles.some(p=>p.phrase==='小派')");
  await evaluate("id('close-settings').click()");
  await wait("!id('settings').open");
  await evaluate("gestureWake=false; window.zhWake=[]; void listen('tutor', e => window.zhWake.push([e.payload.kind,e.payload.data.wake]))");
  for (const name of ["train-zh-4.wav", "zh.wav"]) {
    // Isolate voice input. The video fixture also contains a pointing gesture.
    await copyFile(resolve(dir, name), replay);
    await evaluate("window.zhWake=[]; id('start-live').click()");
    try {
      await wait("window.zhWake.some(([kind,word])=>kind==='listening' && word==='zh')");
    } catch (err) {
      console.error("Live wake", name, await evaluate("({profile:prefs.wakeProfiles,events:window.zhWake.filter(([k])=>!['preview','meter'].includes(k)).slice(-12),mic:slots.microphone})"));
      throw err;
    }
    await evaluate("endStudy(false); runInOrder(()=>Promise.resolve())");
  }
  console.log("Chinese five-sample calibration, noisy final retry, saving and live wake passed.");
}
