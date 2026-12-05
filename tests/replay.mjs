// Replay the native worker over its production IPC. No audio leaves this process.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../", import.meta.url));
const fixtures = resolve(root, "local-data/tutor-test");
const exe = process.env.STUDYPAL_TEST_EXE || resolve(root, "target/debug/studypal.exe");
for (const lang of ["zh", "en", "quiet", "gesture"]) {
  const gesture = lang === "gesture";
  const child = spawn(exe, ["--sensors", "--zh", "小派", "--en", "Hey Pal", "--wav", resolve(fixtures, (gesture ? "quiet" : lang) + ".wav"), "--video", resolve(fixtures,"sheet.avi"), "--rotation", "0", "--gesture-wake", gesture ? "on" : "off"], {windowsHide: true, stdio:["pipe","pipe","inherit"]});
  const exit = once(child, "exit");
  const reader = createInterface({input:child.stdout});
  const timeout = setTimeout(() => child.kill(), 30000);
  let wake, ready, pointed, utterance, sampled, frames=0;
  let started, firstWake, wakes = 0, sawPartial = false, sawFull = false;
  try {
    for await(const line of reader) {
      const event = JSON.parse(line);
      if (["camera_error","mic_error","error"].includes(event.kind)) throw Error(event.message);
      if (event.kind === "ready") ready=true;
      if (event.kind === "listening") {
        wake=event.wake;
        wakes++;
        firstWake ??= performance.now();
      }
      if (event.kind === "utterance") utterance=event;
      if (event.kind === "typed") sampled=event.scene;
      if(event.kind === "preview"){
        frames++;pointed ||= event.point;
        if (gesture && event.gesture_progress != null) {
          started ??= performance.now();
          sawPartial ||= event.gesture_progress > 0 && event.gesture_progress < 1;
          sawFull ||= event.gesture_progress === 1;
        } else if (!gesture) assert.equal(event.gesture_progress, null);
        if(lang === "quiet" && frames>180 && pointed && !sampled && frames%20===0) child.stdin.write('{"action":"text","value":"fixture"}\n');
      }
      if (gesture ? utterance && performance.now() - firstWake > 3600 : utterance || sampled) break;
    }
    assert.ok(ready && pointed, "Expected microphone and visible pointed page");
    if(lang==="quiet"){assert.equal(wake,undefined);assert.ok(sampled?.roi && sampled?.page);}
    else {
      assert.equal(wake,lang);assert.ok(utterance?.scene?.roi && utterance.scene.page);
      if (gesture) {
        assert.ok(sawPartial && sawFull && firstWake - started >= 1350, "Missing timed progress ring");
        assert.equal(wakes, 1, "Holding the same point must only wake once");
      }
      assert.equal(Buffer.from(utterance.wav,"base64").toString("ascii",0,4),"RIFF");
      assert.ok(Buffer.from(utterance.wav,"base64").length>64000);
    }
    console.log(lang, "passed", {previewFrames:frames, pointedPage:!!pointed});
  } finally {clearTimeout(timeout); child.stdin.end(); if(child.exitCode===null) child.kill();await exit;}
}
