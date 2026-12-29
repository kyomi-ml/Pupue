// Render a 2:1 link card from the actual overview and a short 1080p UI tour.
// The soundtrack, fonts and product assets come from this repository.
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
import { readFile, rename } from "node:fs/promises";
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
  <h1>Silune</h1><p>Screen recording<br>and instant replay</p><small>Windows x64</small></main>
  <img class="product" src="${await asset("media/studio-en.png","image/png")}">`);
  await page.evaluate(async () => { await document.fonts.ready; await Promise.all([...document.images].map(img => img.decode())); });
  await page.screenshot({path:local("media/social-preview.jpg"),type:"jpeg",quality:95});
  await page.close();
  await renderFilm(browser);
  for (const lang of ["en","ru"]) for(const name of ["studio","recording-active","clips"]){
    const base=name+"-"+lang;
    const args=name==="studio"?["-lossless","1"]:["-quality","96","-compression_level","6"];
    const proc=spawn(process.env.FFMPEG||"ffmpeg",["-v","error","-y","-i",local("media/"+base+".png"),
      "-c:v","libwebp",...args,"-frames:v","1",local("site/artwork/"+base+".webp")],{windowsHide:true,stdio:"inherit"});
    if((await once(proc,"close"))[0]!==0)throw Error("Could not encode "+base);
  }
} finally { await browser.close(); }

async function renderFilm(browser) {
  // Export the UI with recording-browser-test and clips-browser-test.
  // Keep the original local audio edits in sync with the camera movements.
  const names = ["studio-ru", "recording-active-ru", "recording-mixer-ru", "clips-ru", "studio-en"];
  const labels = ["Overview", "Instant replay", "Audio mixer", "Clips", "Record for Windows"];
  const shots = [[0, 2.8], [3.2, 6], [10, 13], [37.6, 40.6], [45, 48]];
  const fps = 60;
  const boundaries = [0];
  for (const [a, b] of shots) boundaries.push(boundaries.at(-1) + Math.round((b - a) * fps));
  const filters = shots.map(([a,b], i) =>
    `[1:a]atrim=start=${a}:end=${b},asetpts=PTS-STARTPTS,afade=in:d=0.04,afade=out:st=${(b-a-0.09).toFixed(2)}:d=0.08[a${i}]`);
  filters.push(shots.map((_,i)=>`[a${i}]`).join("")+`concat=n=${shots.length}:v=0:a=1[a]`);

  const temporary = local("media/silune-short.partial.mp4");
  const encoder = spawn(process.env.FFMPEG || "ffmpeg", [
    "-hide_banner", "-loglevel", "error", "-y", "-f", "image2pipe", "-vcodec", "mjpeg",
    "-framerate", String(fps), "-i", "pipe:0", "-i", local("media/silune-6.mp4"),
    "-filter_complex", filters.join(";"), "-map", "0:v", "-map", "[a]",
    "-vf", "scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p",
    "-colorspace", "bt709", "-c:v", "libx264", "-threads", "4", "-crf", "16", "-preset", "fast",
    "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", temporary,
  ], {windowsHide:true,stdio:["pipe","inherit","inherit"]});
  const done = once(encoder, "close");
  try {
    const page = await browser.newPage({ offline: true, viewport: { width: 1920, height: 1080 } });
    const panels = await Promise.all(names.map(async name => `<img class="screen" src="${await asset("media/" + name + ".png","image/png")}">`));
    await page.setContent(`<!doctype html><meta charset="utf-8"><style>
      @font-face{font-family:Inter;src:url("${await asset("frontend/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2","font/woff2")}") format("woff2")}
      body{margin:0;overflow:hidden;background:radial-gradient(ellipse at 60% -28%,#4b4d51 0,#1d1e21 48%,#070709 90%);height:1080px;color:#fff;font-family:Inter,sans-serif}
      header{position:absolute;inset:18px auto auto 48px;display:flex;align-items:center;gap:12px;font-size:29px;font-weight:580;letter-spacing:-1.6px}
      header img{width:40px;height:40px} header span{font-size:23px;color:#c7c7cb;font-weight:450;letter-spacing:-.7px}
      main{position:absolute;inset:0;perspective:3800px}
      .screen{position:absolute;left:50%;top:50%;height:872px;max-width:1400px;object-fit:contain;opacity:0;filter:drop-shadow(0 34px 38px #000b);will-change:transform,opacity}
      footer{position:absolute;left:48px;right:48px;bottom:20px;display:flex;align-items:center;gap:14px;color:#bfc0c6;font-size:21px;letter-spacing:.03em}
      small{margin-left:auto;font-size:16px;letter-spacing:.18em}i{height:3px;width:62px;background:#ffffff33;border-radius:4px}i.on{background:#eee}
    </style><main>${panels.join("")}</main>
    <header><img src="${await asset("assets/silune/mark.svg","image/svg+xml")}">Silune <span>Overview</span></header>
    <footer>${names.map(()=>"<i></i>").join("")}<small>WINDOWS &nbsp; / &nbsp; DEMO</small></footer>`);
    await page.evaluate(async () => { await document.fonts.ready; await Promise.all([...document.images].map(img => img.decode())); });
    for (let frame = 0; frame < boundaries.at(-1); frame++) {
      await page.evaluate(({frame, boundaries, labels}) => {
        const current = boundaries.findIndex(n => n > frame) - 1;
        document.querySelector("header span").textContent=labels[current];
        const smooth = x => (1 - Math.cos(Math.PI * Math.max(0, Math.min(1,x)))) / 2;
        document.querySelectorAll("header,footer").forEach(el => { el.style.opacity = smooth((frame-109)/24); });
      document.querySelectorAll("i").forEach((el,i) => el.classList.toggle("on",i===current));
        document.querySelectorAll(".screen").forEach((el,i) => {
          const start = boundaries[i], end = boundaries[i+1];
          const pan = smooth((frame - start) / (end - start));
          const enter = i===0 ? 1 : smooth((frame - start + 4) / 10);
          const leave = i===boundaries.length-2 ? 0 : smooth((frame - end + 6) / 10);
          const alpha = enter * (1 - leave);
          el.style.opacity = alpha;
          if(!alpha) return;
          const direction = i%2 ? -1 : 1;
          const tilt = direction * (1 - pan) * (i===0 ? -10 : -6) + (1-enter-leave) * 9;
          const x = direction * (pan-1)*58 + (1-enter-leave)*96;
          const scale = 1 + (i===0 ? .43 : .035) * (1 - pan) - .07*(1-alpha);
          el.style.transform = `translate(-50%, -50%) translateX(${x}px) rotateY(${tilt}deg) rotateX(${3*(1-pan)}deg) scale(${scale})`;
        });
      }, {frame,boundaries,labels});
      const bytes=await page.screenshot({type:"jpeg",quality:96});
      if(!encoder.stdin.write(bytes)) await once(encoder.stdin, "drain");
      if(frame%120===0) console.log("Frame",frame,"/",boundaries.at(-1));
    }
    encoder.stdin.end();
    const [code] = await done;
    if (code !== 0) throw new Error("Film encoder failed: "+code);
    await rename(temporary,local("media/silune-short.mp4"));
  } finally {
    if (!encoder.stdin.writableEnded) encoder.stdin.destroy();
  }
}
