// Static export with no server API. Use the same lockfile, components and fonts
// as the Windows frontend. Run from any working directory.
import { createRequire } from "node:module";
import { mkdir, copyFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { languages, pages, route } from "./catalog.mjs";
import { artwork, file, widths } from "./illustrations.mjs";
const local = (file) => fileURLToPath(new URL(file, import.meta.url));
const requireApp = createRequire(local("../frontend/package.json"));
const { build } = requireApp("esbuild");
const shared = {
  absWorkingDir: local("."),
  bundle: true,
  jsx: "automatic",
  nodePaths: [local("../frontend/node_modules")],
  define: { "process.env.NODE_ENV": '"production"' },
  logLevel: "warning",
};
await mkdir(local("dist/assets"), { recursive: true });
const inputs = {
  "mark.svg": "../assets/silune/mark.svg",
  "ulx.png": "../assets/silune/ulx.png",
  "zowie.png": "../assets/silune/zowie.png",
  "social-preview.jpg": "../media/social-preview.jpg",
  "silune-short.mp4": "../media/silune-short.mp4",
  "overview.png": "../media/studio-en.png",
  "studio-en.webp": "artwork/studio-en.webp",
  "studio-ru.webp": "artwork/studio-ru.webp",
  "studio-en.png": "../media/studio-en.png",
  "studio-ru.png": "../media/studio-ru.png",
  "style.css": "style.css",
  "LICENSES.txt": "../frontend/LICENSES.txt",
  "LICENSE.txt": "../LICENSE",
};
for (const name of ["clips", "recording-active"]) for (const lang of ["en","ru"]) {
  const base = name + "-" + lang;
  inputs[base + ".png"] = "../media/" + base + ".png";
  inputs[base + ".webp"] = "artwork/" + base + ".webp";
}
for (const subset of ["latin", "cyrillic"]) {
  inputs[subset + ".woff2"] =
    "../frontend/node_modules/@fontsource-variable/inter/files/inter-" + subset + "-wght-normal.woff2";
}
for (const name of Object.keys(artwork)) {
  for (const width of widths(name)) inputs[file(name, width)] = "artwork/" + file(name, width);
}
await Promise.all([
  ...Object.entries(inputs).map(([out, path]) => copyFile(local(path), local("dist/assets/" + out))),
  build({ ...shared, entryPoints: ["render.jsx"], platform: "node", outfile: "build/render.cjs" }),
  build({ ...shared, entryPoints: ["client.jsx"], minify: true,
    target: ["chrome110", "safari16", "firefox110"], outfile: "dist/assets/client.js" }),
]);
const { render } = createRequire(import.meta.url)("./build/render.cjs");
for (const lang of languages) {
  for (const id of Object.keys(pages)) {
    const file = route(lang, id);
    const path = "dist/" + file;
    await mkdir(local(path.slice(0, path.lastIndexOf("/") + 1)), { recursive: true });
    await writeFile(local(path), render({ lang, id }));
  }
}
console.log("Silune site • " + Object.keys(pages).length * languages.length + " static pages in site/dist");
