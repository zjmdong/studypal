import { readdirSync, writeFileSync } from "node:fs";
const kws = process.env.KWS;
const resources = {"licenses/":"licenses/", "macos/en.lproj/":"en.lproj/", "macos/zh-Hans.lproj/":"zh-Hans.lproj/"};
for (const name of readdirSync("local-data/models").filter(n => n.endsWith(".onnx")))
  resources["local-data/models/" + name] = "models/" + name;
for (const name of ["tokens.txt", "en.phone", ...["encoder","decoder","joiner"].map(n => n+"-epoch-13-avg-2-chunk-8-left-64.onnx")])
  resources["local-data/models/" + kws + "/" + name] = "models/" + kws + "/" + name;
const config = {bundle:{active:true,resources,createUpdaterArtifacts:Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY),
  macOS:{frameworks:[process.env.OPENCV_DYLIB,"libonnxruntime.dylib","libsherpa-onnx-c-api.dylib"].map(f=>"local-data/native-build/frameworks/"+f)}}};
if (process.env.STUDYPAL_BUILD_MODE === "--fixture-app") {
  if (!process.env.FIXTURE_VERSION || !process.env.FIXTURE_PUBLIC_KEY) throw Error("Missing disposable updater configuration");
  config.version = process.env.FIXTURE_VERSION;
  config.plugins = {updater:{pubkey:process.env.FIXTURE_PUBLIC_KEY, requireSignedVersion:true}};
}
writeFileSync(process.argv[2],JSON.stringify(config));
