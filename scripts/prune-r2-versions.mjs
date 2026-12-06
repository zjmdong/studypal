import {execFileSync} from "node:child_process";
import {resolve} from "node:path";
import {fileURLToPath} from "node:url";

const root = "studypal/";
const stableDirectory = /^studypal\/v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)\/$/;

export function planRetention(prefixes, manifest) {
  const {version, platforms} = manifest;
  const latest = root + "v" + version + "/";
  const assets = Object.values(platforms ?? {});
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+(?:-[\da-z-]+(?:\.[\da-z-]+)*)?(?:\+[\da-z-]+(?:\.[\da-z-]+)*)?$/i.test(version)
      || !assets.length || !assets.every(asset => new URL(asset.url).pathname.startsWith("/" + latest))) {
    throw new Error("The mirror manifest does not identify a consistent version directory");
  }
  if (!Array.isArray(prefixes)) throw new Error("Invalid R2 prefix listing");

  const versions = [];
  for (const prefix of new Set(prefixes)) {
    if (typeof prefix !== "string") throw new Error("Invalid R2 directory name");
    const match = stableDirectory.exec(prefix);
    if (match) versions.push({prefix, parts: match.slice(1).map(BigInt)});
  }
  versions.sort((a, b) => {
    for (let i = 0; i < 3; i++) {
      if (a.parts[i] !== b.parts[i]) return a.parts[i] > b.parts[i] ? -1 : 1;
    }
    return 0;
  });

  const keep = [], remove = [];
  for (const [rank, {prefix}] of versions.entries()) {
    if (rank < 3 || prefix === latest) keep.push(prefix);
    else remove.push(prefix);
  }
  return {latest, keep, remove};
}

export function pruneMirror(bucket, aws, log = console.log, warn = console.warn) {
  // With JSON output the AWS CLI collects CommonPrefixes across every page.
  const prefixes = JSON.parse(aws(["s3api", "list-objects-v2", "--bucket", bucket,
    "--prefix", root, "--delimiter", "/", "--query", "CommonPrefixes[].Prefix", "--output", "json"]));
  const uri = "s3://" + bucket + "/";
  const manifest = JSON.parse(aws(["s3", "cp", uri + root + "latest.json", "-", "--only-show-errors"]));
  const {latest, keep, remove} = planRetention(prefixes ?? [], manifest);
  log("R2 latest (protected): " + latest);
  log("R2 release directories kept: " + (keep.join(", ") || "(none)"));
  if (!remove.length) log("No R2 release directories to delete.");
  for (const prefix of remove) {
    try {
      aws(["s3", "rm", uri + prefix, "--recursive", "--only-show-errors"]);
      log("Deleted R2 directory: " + prefix);
    } catch (error) {
      warn("Could not fully delete " + prefix + ": " + error.message);
    }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [bucket, endpoint] = process.argv.slice(2);
  const warn = message => console.warn("::warning::" + message.replaceAll("%", "%25").replaceAll("\r", "%0D").replaceAll("\n", "%0A"));
  try {
    if (!bucket || !endpoint) throw new Error("Missing R2 bucket or endpoint");
    const connection = ["--endpoint-url", endpoint, "--region", "auto", "--no-cli-pager", "--cli-connect-timeout", "5", "--cli-read-timeout", "15"];
    pruneMirror(bucket, args => execFileSync("aws", [...args, ...connection], {
      encoding: "utf8", maxBuffer: 16 * 1024 * 1024, windowsHide: true,
    }), console.log, warn);
  } catch (error) {
    warn("R2 cleanup skipped: " + error.message);
  }
}
