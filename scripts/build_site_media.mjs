// Render a 2:1 link card from the actual overview and cut a short, synchronized
// version of the repository's existing film. No external images, sound or fonts.
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { readFile } from "node:fs/promises";
const local = (name) => fileURLToPath(new URL("../" + name, import.meta.url));
const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const browser = await chromium.launch({ executablePath: process.env.SILUNE_CHROME || undefined });
const asset = async (path, type) => "data:" + type + ";base64," + (await readFile(local(path))).toString("base64");
try {
  const page = await browser.newPage({ offline: true, viewport: { width: 1280, height: 640 } });
  await page.setContent(`<!doctype html><meta charset="utf-8"><style>
    @font-face{font-family:Inter;src:url("${await asset("frontend/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2","font/woff2")}") format("woff2")}
    body{margin:0;color:white;background:radial-gradient(ellipse at 82% -13%,#616369 0,transparent 58%),linear-gradient(140deg,#1c1d21,#07080a 72%);height:640px;overflow:hidden;font:500 27px Inter}
    main{position:absolute;left:62px;top:125px}
    .icon{width:82px;height:82px;filter:drop-shadow(0 10px 24px #0009)}
    h1{font-size:111px;font-weight:600;letter-spacing:-.07em;margin:19px 0 15px}
    p{margin:0;line-height:1.32;color:#d2d3d8;letter-spacing:-.03em}
    small{display:block;color:#a6a8ad;font-size:17px;margin-top:41px;letter-spacing:.08em;text-transform:uppercase}
    .product{position:absolute;left:458px;width:762px;top:73px;filter:drop-shadow(0 26px 26px #000c)}
  </style><main><img class="icon" src="${await asset("assets/silune/mark.svg","image/svg+xml")}">
  <h1>Silune</h1><p>Mouse diagnostics<br>and display tests</p><small>Windows x64</small></main>
  <img class="product" src="${await asset("media/overview-6.png","image/png")}">`);
  await page.evaluate(async () => { await document.fonts.ready; await Promise.all([...document.images].map(img => img.decode())); });
  await page.screenshot({path:local("media/social-preview.jpg"),type:"jpeg",quality:95});
} finally { await browser.close(); }

const shots = [[0,2.8],[3.2,6],[10,13],[37.6,40.6],[45,48]];
const filters = shots.flatMap(([a,b],i) => [
  `[0:v]trim=start=${a}:end=${b},setpts=PTS-STARTPTS[v${i}]`,
  `[0:a]atrim=start=${a}:end=${b},asetpts=PTS-STARTPTS,afade=in:d=0.04,afade=out:st=${(b-a-0.09).toFixed(2)}:d=0.08[a${i}]`,
]);
filters.push(shots.map((_,i)=>`[v${i}][a${i}]`).join("")+`concat=n=${shots.length}:v=1:a=1[v][a]`);
execFileSync(process.env.FFMPEG || "ffmpeg", ["-hide_banner","-loglevel","error","-y","-i",local("media/silune-6.mp4"),
  "-filter_complex",filters.join(";"),"-map","[v]","-map","[a]","-c:v","libx264","-crf","19","-preset","fast",
  "-pix_fmt","yuv420p","-c:a","aac","-b:a","192k","-movflags","+faststart",local("media/silune-short.mp4")],{stdio:"inherit"});
