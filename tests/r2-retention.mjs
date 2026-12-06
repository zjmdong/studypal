import assert from "node:assert/strict";
import {test} from "node:test";
import {planRetention, pruneMirror} from "../scripts/prune-r2-versions.mjs";

const dir = version => "studypal/v" + version + "/";
const manifest = version => ({
  version,
  platforms: {"windows-x86_64": {url: "https://mirror.example/" + dir(version) + "setup.exe"}},
});

test("retains the top three numeric versions plus an older published version", () => {
  const candidates = ["1.9.20", "2.0.0", "1.10.0", "1.9.3", "1.2.1", "0.1.0"].map(dir);
  const other = ["studypal/latest.json", "studypal/v1.0.0", "studypal/docs/", "studypal/v1.2/",
    "studypal/v1.0.0-rc.1/", "studypal/v1.0.0+build/", "studypal/v01.2.3/",
    "studypal/v1.0.0/backups/", "studypal/v1.0.0.old/", "other/v1.0.0/"];
  const plan = planRetention([...other, ...candidates, dir("2.0.0")], manifest("0.1.0"));
  assert.deepEqual(plan.keep, ["2.0.0", "1.10.0", "1.9.20", "0.1.0"].map(dir));
  assert.deepEqual(plan.remove, ["1.9.3", "1.2.1"].map(dir));
});

test("handles fewer than three, a latest in the top three, and a prerelease pointer", () => {
  assert.deepEqual(planRetention([], manifest("0.1.0")).remove, []);
  assert.deepEqual(planRetention([dir("1.0.9")], manifest("1.0.9")).keep, [dir("1.0.9")]);
  const versions = ["1.0.1", "1.0.9", "1.0.10", "1.0.9007199254740993", "1.0.9007199254740992"];
  for (const latest of ["1.0.10", "1.0.0-rc.1+build.42"]) {
    const plan = planRetention([...versions, "1.0.0-rc.1+build.42"].map(dir), manifest(latest));
    assert.deepEqual(plan.keep, ["1.0.9007199254740993", "1.0.9007199254740992", "1.0.10"].map(dir));
    assert.deepEqual(plan.remove, ["1.0.9", "1.0.1"].map(dir));
  }
});

test("only removes exact version subtrees and continues after a failed deletion", () => {
  const versions = ["1.0.1", "1.0.10", "1.0.11", "1.0.12", "1.0.13", "1.0.14"].map(dir);
  const objects = new Set([...versions.map(p => p + "setup.exe"), dir("1.0.1") + "nested/file",
    "studypal/v1.0.1", "studypal/docs/file", "studypal/v1.0.1-backup/file", "studypal/latest.json"]);
  const expected = new Set(objects);
  expected.delete(dir("1.0.1") + "setup.exe");
  expected.delete(dir("1.0.1") + "nested/file");
  const uri = "s3://mock-bucket/";
  const logs = [], warnings = [], deleted = [];
  const aws = args => {
    if (args[0] === "s3api") {
      assert.deepEqual(args, ["s3api", "list-objects-v2", "--bucket", "mock-bucket",
        "--prefix", "studypal/", "--delimiter", "/", "--query", "CommonPrefixes[].Prefix", "--output", "json"]);
      return JSON.stringify([...versions, "studypal/docs/", "studypal/v1.0.1-backup/"]);
    }
    if (args[1] === "cp") {
      assert.deepEqual(args, ["s3", "cp", uri + "studypal/latest.json", "-", "--only-show-errors"]);
      return JSON.stringify(manifest("1.0.10"));
    }
    const prefix = args[2].slice(uri.length);
    assert.deepEqual(args, ["s3", "rm", uri + prefix, "--recursive", "--only-show-errors"]);
    deleted.push(prefix);
    if (prefix === dir("1.0.11")) throw new Error("simulated access denied");
    for (const key of objects) if (key.startsWith(prefix)) objects.delete(key);
  };
  pruneMirror("mock-bucket", aws, line => logs.push(line), line => warnings.push(line));
  assert.deepEqual(deleted, ["1.0.11", "1.0.1"].map(dir));
  assert.deepEqual(objects, expected);
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /v1\.0\.11\/.*access denied/);
  assert.ok(logs.some(line => line.includes("kept") && line.includes(dir("1.0.10"))));
  assert.ok(logs.includes("Deleted R2 directory: " + dir("1.0.1")));
});

test("listing or manifest failures prevent every delete", () => {
  const listing = JSON.stringify(["1.0.1", "1.0.2", "1.0.3", "1.0.4"].map(dir));
  for (const [inventory, pointer] of [
    [null, manifest("1.0.4")], [listing, null], [listing, "{bad JSON"],
    [listing, {}], [listing, {...manifest("1.0.1"), version:"1.0.4"}],
    [JSON.stringify([["studypal/v1.0.1/"]]), manifest("1.0.1")],
  ]) {
    let removes = 0;
    const aws = args => {
      if (args[0] === "s3api" && inventory !== null) return inventory;
      if (args[1] === "cp" && pointer !== null) return typeof pointer === "string" ? pointer : JSON.stringify(pointer);
      if (args[1] === "rm") removes++;
      throw new Error("simulated read failure");
    };
    assert.throws(() => pruneMirror("mock-bucket", aws));
    assert.equal(removes, 0);
  }
});
