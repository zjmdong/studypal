import assert from "node:assert/strict";
import { copyFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";

export async function trainingChecks(evaluate, until, dir, replay, cdp) {
  const fixture = (name) => copyFile(resolve(dir, name + ".wav"), replay);
  const wait = (expression, ms = 12000) =>
    until(() => evaluate(expression), ms, expression);
  const open = async () => {
    await evaluate("id('open-wake-training').click()");
    await wait("id('wake-dialog').open && !id('train-record').disabled");
  };
  const close = async () => {
    await evaluate("id('train-close').click()");
    await wait("!settings.training.active && !id('open-wake-training').disabled");
  };
  const take = async (name) => {
    await fixture(name);
    await evaluate("id('train-record').click()");
    await wait("!settings.training.active.busy", 20000);
    return evaluate("id('train-status').textContent");
  };

  await evaluate("settings.open('voice'); settings.controls.customWake.value='Hello Friend'");
  await open();
  assert.equal(await evaluate("id('train-phrase').value"), "Hello Friend");
  await fixture("quiet");
  await evaluate("id('train-record').click()");
  await wait("id('train-status').textContent.includes('请说')");
  await close();
  assert.deepEqual(await evaluate("settings.wakeProfiles"), []);
  await open();
  await evaluate("id('train-phrase').value='小派'; id('train-phrase').dispatchEvent(new Event('change'))");
  assert.match(await take("zh"), /已录入/);
  await close();
  await open();
  assert.match(await take("quiet"), /未能确认/);
  assert.equal(await evaluate("id('train-progress').value"), 0);
  for (let i = 0; i < 4; i++) {
    const status = await take("train-" + i);
    assert.equal(await evaluate("id('train-progress').value"), i + 1, status);
  }
  const screenshot = await cdp("Page.captureScreenshot", { format: "png" });
  await writeFile(resolve(dirname(replay), "verification.png"), Buffer.from(screenshot.data, "base64"));
  assert.match(await take("quiet"), /未能确认/);
  assert.deepEqual(await evaluate("settings.wakeProfiles"), []);
  const verified = await take("train-4");
  assert.equal(await evaluate("id('train-progress').value"), 5, verified);
  await close();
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
  await evaluate("window.trainingEvents=[]; void listen('tutor', (e)=>window.trainingEvents.push([e.payload.kind,e.payload.data.wake])); id('start-live').click()");
  await wait("window.trainingEvents.some(([kind,w])=>kind==='listening' && w==='custom')", 16000);
  await fixture("quiet");
  await evaluate("settings.open('voice')");
  await open();
  assert.equal(await evaluate("id('train-forget').hidden"), false);
  await evaluate("id('train-forget').click()");
  await wait("!settings.training.active");
  await evaluate("id('save-settings').click()");
  await wait("readPrefs().wakeProfiles.length === 0");
  await evaluate("id('close-settings').click(); endStudy(false)");
  console.log("Five offline voice samples, retry, cancellation, persistent calibration, live custom wake and reset passed.", profile);
}
