// npm ci && npm run build. A committed, self-contained view keeps cargo build offline.
import { build } from "esbuild";
import fs from "node:fs";
import { fileURLToPath } from "node:url";
process.chdir(fileURLToPath(new URL(".", import.meta.url)));
const read = (p) => fs.readFileSync(p, "utf8");
const output = await build({
  absWorkingDir: process.cwd(),
  entryPoints: ["app.jsx"],
  bundle: true,
  loader: { ".wav": "dataurl" },
  jsx: "automatic",
  minify: true,
  write: false,
  legalComments: "inline",
  charset: "utf8",
  target: "chrome110",
  define: { "process.env.NODE_ENV": '"production"' },
});
// Trim line-end padding in embedded shader strings for reproducible source checks.
const js = output.outputFiles[0].text
  .replace(/^[ \t]*\t[ \t]*/gm, (indent) => indent.replaceAll("\t", "  "))
  .replace(/[ \t]+$/gm, "")
  .replaceAll("</script", "<\\/script");
const fonts = ["latin", "cyrillic"]
  .map((alphabet, i) => {
    const b64 = fs
      .readFileSync(
        "node_modules/@fontsource-variable/inter/files/inter-" +
          alphabet +
          "-wght-normal.woff2",
      )
      .toString("base64");
    return (
      "@font-face{font-family:Silune;src:url(data:font/woff2;base64," +
      b64 +
      ') format("woff2");font-weight:100 900;unicode-range:' +
      (i ? "U+0400-052F" : "U+0000-03FF,U+2000-206F,U+20AC") +
      "}"
    );
  })
  .join("");
const html =
  "<!doctype html><html lang=\"ru\"><head><meta charset=\"UTF-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data: blob:; media-src 'self' data: blob:; font-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; object-src 'none'; base-uri 'none'; form-action 'none'\"><title>Silune</title><style>" +
  fonts +
  read("style.css") +
  read("lab.css") +
  read("studio.css") +
  read("recording.css") +
  read("vault.css") +
  read("desktop.css") +
  read("clips.css") +
  '</style></head><body><div id="root"></div><script>' +
  js +
  "</script></body></html>\n";
if (Buffer.byteLength(html, "utf8") > 1800000)
  throw Error("WebView2 document too large");
fs.writeFileSync("silune.html", html);
const notices = [
  "glass",
  "node_modules/@fontsource-variable/inter",
  "node_modules/@ui-sdk/core",
  "node_modules/@ui-sdk/react",
  "node_modules/react",
  "node_modules/react-dom",
  "node_modules/scheduler",
  "node_modules/lucide-react",
].map(
  (p) => p.replace("node_modules/", "") + "\n" + read(p + "/LICENSE").trim(),
);
notices.push("Luma 3.4.0 · kyomi-ml, GPL-3.0-only\nBackground shader, adapted for the shared Silune drawing surface. See frontend/material.js and the GNU GPL v3 in LICENSE.");
const optics = read("glass/glass-surface.tsx").match(
  /\/\/   MIT License[\s\S]+?OTHER DEALINGS IN THE SOFTWARE\./,
);
if (!optics) throw Error("Missing glass material notice");
notices.push(optics[0].replace(/^\/\/ */gm, ""));
fs.writeFileSync(
  "LICENSES.txt",
  notices.join("\n\n").replace(/[ \t]+$/gm, "") + "\n",
);
// The preview is optional and uses synthetic values only. It never contains a host bridge.
if (process.argv[2] && process.argv[3]) {
  const data = JSON.parse(read(process.argv[2]));
  const png = (p) =>
    "data:image/png;base64," +
    fs.readFileSync("../assets/" + p + ".png").toString("base64");
  data.pictures = {
    logo:
      "data:image/svg+xml;base64," +
      fs.readFileSync("../assets/silune/mark.svg").toString("base64"),
    mouse: png("silune/ulx"),
    monitor: png("silune/zowie"),
  };
  fs.writeFileSync(
    process.argv[3],
    html.replace(
      "<body>",
      () =>
        '<body class="preview"><script>window.preview=' +
        JSON.stringify(data).replaceAll("<", "\\u003c") +
        ";</script>",
    ),
  );
}
