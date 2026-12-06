import assert from "node:assert/strict";
import {createServer} from "node:http";
import {once} from "node:events";
import {readFile, realpath} from "node:fs/promises";
import {join} from "node:path";
import {execFile} from "node:child_process";
import {promisify} from "node:util";
const run = promisify(execFile);
const dir = await realpath(process.argv[2]);
const exe = join(dir,"StudyPal.app/Contents/MacOS/studypal");
const v="0.1.12-test", file="StudyPal_"+v+"_aarch64.app.tar.gz";
const bytes=await readFile(join(dir,file));
const signature=(await readFile(join(dir,file+".sig"),"utf8")).trim();
let damaged=true, downloads=0, manifests=0;
const server=createServer((req,res)=>{
  if(req.url==="/latest.json"){
    manifests++;
    res.setHeader("Content-Type","application/json");
    res.end(JSON.stringify({version:v,notes:"Local bundle replacement",pub_date:"2026-01-01T00:00:00Z",
      platforms:{"darwin-aarch64":{signature,url:origin+"/v"+v+"/"+file}}}));
  } else if (req.url==="/v"+v+"/"+file){
    downloads++;res.end(damaged?bytes.subarray(0,bytes.length-32):bytes);
  } else {res.writeHead(404);res.end();}
});
server.listen(0,"127.0.0.1");await once(server,"listening");
const origin="http://127.0.0.1:"+server.address().port;
const env={...process.env,STUDYPAL_UPDATE_ENDPOINT:[origin+"/latest.json",origin+"/latest.json"].join(",")};
const apply=()=>run(exe,["--test-bundle-update"],{env,timeout:120000});
const version=async()=>(await run(exe,["--version"])).stdout.trim();
try {
  assert.equal(await version(),"StudyPal 0.1.11-test");
  let failure;
  try { await apply(); } catch (err) { failure = err; }
  assert.ok(failure, "Expected damaged download to be rejected");
  if (downloads < 1) {
    console.error("apply() failed before downloading:", {
      manifests, downloads, code: failure.code, signal: failure.signal,
      stdout: failure.stdout, stderr: failure.stderr,
    });
  }
  assert.ok(downloads>=1);
  assert.match(failure.stderr || "", /签名/);
  assert.equal(await version(),"StudyPal 0.1.11-test");
  damaged=false;
  await apply();
  assert.equal(await version(),"StudyPal 0.1.12-test");
  await run("codesign",["--verify","--deep","--strict",join(dir,"StudyPal.app")]);
  await run(exe,["--sensors","--self-check"]);
  console.log("Rejected damaged download, verified signed app, replaced temporary bundle and checked the new binary.");
} finally {server.close();server.closeAllConnections();}
