import assert from "node:assert/strict";
import {createServer} from "node:http";
import {once} from "node:events";
import {basename} from "node:path";
import {readFile} from "node:fs/promises";

export async function updateFixtures(file) {
  assert(file, "Set STUDYPAL_TEST_INSTALLER to the disposable-key 0.1.11-test installer");
  const bytes = await readFile(file);
  const signature = (await readFile(file + ".sig", "utf8")).trim();
  const lines = Buffer.from(signature, "base64").toString().trimEnd().split(/\r?\n/);
  const packet = Buffer.from(lines[1], "base64");
  packet[15] ^= 1;
  lines[1] = packet.toString("base64");
  const tampered = Buffer.from(lines.join("\n")).toString("base64");
  const mirrors = [];
  const version = "0.1.11-test";
  for (const id of ["github", "cloudflare"]) {
    const m = {id, version, mode:"ok", checks:0, downloads:0};
    m.server = createServer((req, res) => {
      if (req.url === "/latest.json") {
        m.checks++;
        if (m.redirect) { res.writeHead(302, {Location: m.redirect}); return res.end(); }
        res.setHeader("Content-Type", "application/json");
        return res.end(JSON.stringify({version:m.version, notes:"**Local update**\n<script>invalidMarkup()</script>",
          pub_date:"2026-12-05T12:00:00Z", platforms:{"windows-x86_64":{
            signature:m.mode === "tamper" ? tampered : signature,
            url:m.origin + "/v" + m.version + "/" + basename(file),
          }}}));
      }
      m.downloads++;
      if (m.mode === "404" || req.url !== "/v" + version + "/" + basename(file)) {
        res.writeHead(404); return res.end();
      }
      res.setHeader("Content-Length", bytes.length);
      if (m.mode === "slow") { res.write(bytes.subarray(0, 8192)); return; }
      res.end(bytes);
    });
    const start = async (port) => {
      m.server.listen(port, "127.0.0.1");
      await once(m.server, "listening");
      m.port = m.server.address().port;
      m.origin = "http://127.0.0.1:" + m.port;
    };
    m.start = () => start(m.port);
    m.stop = async () => {
      if (!m.server.listening) return;
      const closed = once(m.server, "close");
      m.server.close();
      m.server.closeAllConnections();
      await closed;
    };
    await start(0);
    mirrors.push(m);
  }
  return mirrors;
}

export async function updateChecks(evaluate, until, [gh, cf]) {
  const wait = expr => until(() => evaluate(expr), 20000, expr);
  const dismiss = async () => { await evaluate("updates.dismiss()"); await wait("!id('update-dialog').open"); };
  const check = async () => { await evaluate("updates.check(false)"); await wait("updates.phase==='offer' && id('update-dialog').open"); };
  await evaluate("settings.open('updates')");
  await wait("id('settings').open && settings.controls.updateSource.value==='auto'");
  assert.equal(await evaluate("window.__TAURI__.app.getVersion()"), "0.1.10");

  await gh.stop();
  await check();
  assert.equal(await evaluate("updates.notice.source"), "cloudflare");
  assert.ok(await evaluate("id('update-notes').querySelector('strong') && !id('update-notes').querySelector('script')"));
  await dismiss();
  await gh.start();
  const beforeRedirect = cf.checks;
  gh.redirect = cf.origin + "/latest.json";
  await check();
  assert.equal(cf.checks, beforeRedirect + 1, "Debug HTTP redirects must not be followed");
  assert.equal(await evaluate("updates.notice.source"), "cloudflare");
  gh.redirect = null;
  await dismiss();

  gh.mode = "404";
  await check();
  assert.equal(await evaluate("updates.notice.source"), "github");
  await evaluate("updates.download()");
  assert.equal(await evaluate("updates.phase"), "verified");
  assert.equal(await evaluate("updates.progress.source"), "cloudflare");
  assert.ok(await evaluate("!id('update-install').hidden && id('update-status').textContent.includes('管理员')"));
  await dismiss();

  gh.mode = cf.mode = "tamper";
  await check();
  await evaluate("updates.download()");
  assert.equal(await evaluate("updates.phase"), "offer");
  assert.match(await evaluate("id('update-status').textContent"), /github:.*cloudflare:/);
  assert.ok(await evaluate("id('update-install').hidden"));
  // Stop before Windows elevation so the installed copy stays untouched.
  await dismiss();
  cf.mode = "ok";
  await check();
  await evaluate("updates.download()");
  assert.equal(await evaluate("updates.phase + ':' + updates.progress.source"), "verified:cloudflare");
  await dismiss();

  gh.mode = "slow";
  await check();
  const requests = gh.downloads;
  await evaluate("id('update-now').click()");
  await until(() => gh.downloads > requests, 5000, "Slow transfer did not start");
  await evaluate("id('update-cancel').click()");
  await wait("updates.phase==='idle' && !id('update-dialog').open");
  gh.mode = "ok";
  gh.version = "0.1.10";
  await evaluate("updates.check(false)");
  assert.equal(await evaluate("updates.result"), "已是最新版本");
  assert.ok(await evaluate("!id('update-dialog').open"));

  gh.version = "0.1.11-test";
  await check();
  await evaluate("updates.skip()");
  await wait("!id('update-dialog').open");
  await evaluate("storeLocal('updateCheckedAt',0);location.reload()");
  await wait("typeof updates !== 'undefined' && id('start-live')?.onclick != null");
  // Exercise the actual 10-second startup schedule, then the daily guard.
  await wait("updates.result==='已跳过此版本'");
  assert.ok(await evaluate("!id('update-dialog').open"));
  const count = gh.checks;
  await evaluate("updates.check(true)");
  assert.equal(gh.checks, count);
  await evaluate("storeLocal('skippedUpdate',null); updates.configure(prefs)");
  await evaluate("beginStudy()");
  await wait("live && slots.camera.state==='on'");
  await evaluate("storeLocal('updateCheckedAt',0); updates.check(true)");
  assert.ok(await evaluate("updates.phase==='offer' && !id('update-dialog').open"));
  await evaluate("endStudy()");
  await wait("!live && id('update-dialog').open");
  await dismiss();
  console.log("Updater passed: unreachable source, 404, invalid signatures, verified fallback, cancel, current version, persistently skipped version, daily limit and live-session deferral.");
}
