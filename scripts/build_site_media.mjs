// Render the link card and website screenshots from the native recording UI.
// The 1.0.0 film is an archive asset. Its generator lives at the v1.0.0 tag.
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
const local = (name) => fileURLToPath(new URL("../" + name, import.meta.url));
const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
  headless: true,
  args: ["--mute-audio", "--disable-background-networking"],
});
const asset = async (path, type) => "data:" + type + ";base64," + (await readFile(local(path))).toString("base64");
try {
  const page = await browser.newPage({ offline: true, viewport: { width: 1280, height: 640 } });
  await page.setContent(`<!doctype html><meta charset="utf-8"><style>
    @font-face{font-family:Inter;src:url("${await asset("site/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2","font/woff2")}") format("woff2")}
    body{margin:0;color:white;background:radial-gradient(ellipse at 82% -13%,#616369 0,transparent 58%),linear-gradient(140deg,#1c1d21,#07080a 72%);height:640px;overflow:hidden;font:500 27px Inter}
    main{position:absolute;left:62px;top:125px}
    .icon{width:82px;height:82px;filter:drop-shadow(0 10px 24px #0009)}
    h1{font-size:111px;font-weight:600;letter-spacing:-.07em;margin:19px 0 15px}
    p{margin:0;line-height:1.32;color:#d2d3d8;letter-spacing:-.03em}
    small{display:block;color:#a6a8ad;font-size:17px;margin-top:41px;letter-spacing:.08em;text-transform:uppercase}
    .product{position:absolute;left:458px;width:762px;top:73px;border-radius:22px;filter:drop-shadow(0 26px 26px #000c)}
  </style><main><img class="icon" src="${await asset("assets/silune/mark.svg","image/svg+xml")}">
  <h1>Silune</h1><p>Screen recording<br>and instant replay</p><small>Windows x64</small></main>
  <img class="product" src="${await asset("media/studio-en.png","image/png")}">`);
  await page.evaluate(async () => { await document.fonts.ready; await Promise.all([...document.images].map(img => img.decode())); });
  await page.screenshot({path:local("media/social-preview.jpg"),type:"jpeg",quality:95});
  await page.close();
  for (const lang of ["en","ru"]) for(const name of ["studio","recording-active","clips"]){
    const base=name+"-"+lang;
    const args=name==="studio"?["-lossless","1"]:["-quality","96","-compression_level","6"];
    const proc=spawn(process.env.FFMPEG||"ffmpeg",["-v","error","-y","-i",local("media/"+base+".png"),
      "-c:v","libwebp",...args,"-frames:v","1",local("site/artwork/"+base+".webp")],{windowsHide:true,stdio:"inherit"});
    if((await once(proc,"close"))[0]!==0)throw Error("Could not encode "+base);
  }
} finally { await browser.close(); }
