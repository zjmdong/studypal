import assert from "node:assert/strict";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";

export async function developerChecks(evaluate, until, cdp, shots, exports) {
  const shortcut = async () => {
    const event = { key: "D", code: "KeyD", windowsVirtualKeyCode: 68, modifiers: 10 };
    await cdp("Input.dispatchKeyEvent", {type:"keyDown", ...event});
    await cdp("Input.dispatchKeyEvent", {type:"keyUp", ...event});
  };
  const capture = async name => {
    const shot = await cdp("Page.captureScreenshot", {format:"png"});
    await writeFile(resolve(shots, name), Buffer.from(shot.data,"base64"));
  };
  assert.equal(await evaluate("id('developer-entry').getClientRects().length"),0);
  await capture("developer-off.png");
  await shortcut();
  await until(() => evaluate("!id('developer-entry').hidden && loadLocal('developerMode',false)"),3000,"Shortcut did not enable developer mode");
  await cdp("Page.reload");
  await until(() => evaluate("Boolean(document.getElementById('developer-entry')?.getClientRects().length && document.getElementById('start-live')?.onclick)"),8000,"Developer preference did not survive reload");
  await evaluate("id('developer-entry').click(); id('dev-demo').click()");
  await until(() => evaluate("id('dev-detail').textContent.includes('tutor-demo')"),5000,"Demo notification missing");
  assert.equal(await evaluate("id('dev-detail').querySelectorAll('tbody tr').length"),7);
  await capture("developer-on.png");
  await evaluate("id('dev-export').click()");
  const file = await until(async () => (await readdir(exports)).find(n => /^StudyPal-turn-.*\.json$/.test(n)),5000,"No JSON export");
  const record = JSON.parse(await readFile(resolve(exports,file),"utf8"));
  assert.equal(record.status,"completed"); assert.equal(record.requests.length,2);
  assert.equal(record.tools.length,2); assert.equal(record.ledgers[0].blocks.length,7);
  assert.equal(record.requests[1].at(-1).role,"tool");
  assert(record.total_ms >= record.first_ms && record.first_ms >= 0);
  assert.equal(record.usage.output,24);
  await shortcut();
  await until(() => evaluate("id('developer-entry').hidden && !id('developer-panel').open"),3000,"Shortcut did not disable developer mode");
  assert.deepEqual(await evaluate("invoke('developer_turns')"),[]);
}
