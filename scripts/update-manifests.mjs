// Each platform update package has a sibling .sig. Verify both before producing either manifest.
import assert from "node:assert/strict";
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFile, mkdir, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";

const [version, output, ...installers] = process.argv.slice(2);
assert(version && output && installers.length === 2, "Usage: node scripts/update-manifests.mjs VERSION OUTPUT WINDOWS_EXE MACOS_APP_TAR_GZ");
const artifacts = new Map([
  [`StudyPal_${version}_x64-setup.exe`, "windows-x86_64"],
  [`StudyPal_${version}_aarch64.app.tar.gz`, "darwin-aarch64"],
]);
const config = JSON.parse(await readFile("tauri.conf.json", "utf8"));

// Tauri wraps the minisign public key and detached signature in base64.
// Check both the installer signature and the signed version in its trusted comment.
const lines = (encoded) => Buffer.from(encoded, "base64").toString("utf8").trimEnd().split(/\r?\n/);
const key = Buffer.from(lines(config.plugins.updater.pubkey)[1], "base64");
const ed25519 = createPublicKey({
  key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), key.subarray(10)]),
  format: "der", type: "spki",
});

async function verifyPackage(installer) {
  const signature = (await readFile(installer + ".sig", "utf8")).trim();
  const [, packet64, comment, global64] = lines(signature);
  const packet = Buffer.from(packet64, "base64");
  assert.equal(key.length, 42);
  assert.equal(packet.length, 74);
  assert(key.subarray(2, 10).equals(packet.subarray(2, 10)), "Updater public key ID mismatch");
  assert.equal(packet.toString("ascii", 0, 2), "ED", "Expected a prehashed minisign signature");
  const digest = createHash("blake2b512").update(await readFile(installer)).digest();
  assert(verify(null, digest, ed25519, packet.subarray(10)), "Installer signature verification failed");
  assert(comment.startsWith("trusted comment: "));
  const trusted = comment.slice("trusted comment: ".length);
  assert(verify(null, Buffer.concat([packet.subarray(10), Buffer.from(trusted)]), ed25519, Buffer.from(global64, "base64")), "Invalid trusted comment");
  assert(trusted.split("\t").includes("version:" + version), "Signed version mismatch");
  return signature;
}

const packages = [];
for (const installer of installers) {
  const file = basename(installer);
  const platform = artifacts.get(file);
  assert(platform, "Unexpected or duplicate update file: " + file);
  artifacts.delete(file);
  packages.push({file, platform, signature: await verifyPackage(installer)});
}
const sources = JSON.parse(await readFile("src/update_sources.json", "utf8"));
const notes = (await readFile(`docs/releases/v${version}.md`, "utf8")).trim();
const pub_date = new Date().toISOString();
for (const {id, releases} of sources) {
  const platforms = Object.fromEntries(packages.map(({file, platform, signature}) => [
    platform, {signature, url: new URL(`v${version}/${encodeURIComponent(file)}`, releases).href},
  ]));
  const manifest = {version, notes, pub_date, platforms};
  await mkdir(join(output, id), {recursive: true});
  await writeFile(join(output, id, "latest.json"), JSON.stringify(manifest, null, 2) + "\n");
}
console.log("Verified installer and signed version; wrote both update manifests.");
