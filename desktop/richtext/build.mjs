import { build } from "esbuild";
import {
  readFile,
  writeFile,
  copyFile,
  mkdir,
  readdir,
} from "node:fs/promises";
const dest = "../frontend/vendor";
await mkdir(dest + "/fonts", { recursive: true });
const bundle = await build({
  metafile: true,
  entryPoints: ["reader.js"],
  bundle: true,
  platform: "browser",
  minify: true,
  outfile: dest + "/reader.js",
  alias: {
    "katex/contrib/mhchem": "./node_modules/katex/dist/contrib/mhchem.mjs",
    katex: "./node_modules/katex/dist/katex.mjs",
  },
  legalComments: "eof",
});
const dist = "node_modules/katex/dist";
const css = (await readFile(dist + "/katex.min.css", "utf8")).replace(
  /,url\(fonts\/[^)]+\) format\("(woff|truetype)"\)/g,
  "",
);
await writeFile(dest + "/reader.css", css);
for (const name of await readdir(dist + "/fonts"))
  if (name.endsWith(".woff2"))
    await copyFile(dist + "/fonts/" + name, dest + "/fonts/" + name);
const notices = [];
const packages = new Set();
for (const file of Object.keys(bundle.metafile.inputs)) {
  const root = file.match(/^(.*\/node_modules\/(?:@[^/]+\/)?[^/]+)\//)?.[1];
  if (root) packages.add(root);
}
for (const root of [...packages].sort()) {
  const pkg = JSON.parse(await readFile(root + "/package.json", "utf8")).name;
  const license = (await readdir(root)).find((name) =>
    /^licen[sc]e(\.|$)/i.test(name),
  );
  if (license)
    notices.push(pkg + "\n" + (await readFile(root + "/" + license, "utf8")));
}
notices.push(await readFile("font-license.txt", "utf8"));
await writeFile(dest + "/LICENSES.txt", notices.join("\n\n"));
