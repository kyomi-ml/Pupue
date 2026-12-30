// Render a 2:1 link card from the actual overview and a short 1080p UI tour.
// The soundtrack, fonts and product assets come from this repository.
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
import { readFile, rename, rm } from "node:fs/promises";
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
  <h1>Silune</h1><p>Recording, replay<br>and live streaming</p><small>1.0 &nbsp; / &nbsp; Windows x64</small></main>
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
  // Native Direct2D frames from scripts/render_silune.ps1 -PublishMedia.
  // Keep the five cuts aligned with the existing 14.6-second local audio edit.
  const shots = [
    { image: "studio-scenes-ru", title: "Scenes", frames: 168 },
    { image: "studio-editor-ru", title: "Clip editor", frames: 168 },
    { image: "recording-active-ru", title: "Recording", frames: 180 },
    { image: "recording-mixer-ru", title: "Audio mixer", frames: 180 },
    { image: "studio-en", title: "Overview", frames: 180 },
  ];
  const fps = 60;
  const boundaries = [0];
  for (const { frames } of shots) boundaries.push(boundaries.at(-1) + frames);
  const output = local("media/silune-short.mp4");
  const temporary = local("media/silune-short." + process.pid + ".partial.mp4");
  const encoder = spawn(process.env.FFMPEG || "ffmpeg", [
    "-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-f", "image2pipe", "-vcodec", "mjpeg",
    "-framerate", String(fps), "-i", "pipe:0", "-i", output,
    "-map", "0:v:0", "-map", "1:a:0", "-map_metadata", "-1",
    "-metadata", "title=Silune 1.0.0", "-metadata", "comment=" + shots.map(s => s.title).join(" / "),
    "-vf", "scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=yuv420p",
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
    "-c:v", "libx264", "-threads", "4", "-crf", "16", "-preset", "fast",
    "-c:a", "copy", "-movflags", "+faststart", temporary,
  ], {windowsHide:true,stdio:["pipe","inherit","inherit"]});
  const done = once(encoder, "close");
  try {
    const page = await browser.newPage({ offline: true, viewport: { width: 1920, height: 1080 } });
    const panels = await Promise.all(shots.map(async ({ image }) =>
      `<img class="screen" src="${await asset("media/" + image + ".png","image/png")}">`));
    await page.setContent(`<!doctype html><meta charset="utf-8"><style>
      @font-face{font-family:Inter;src:url("${await asset("site/node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2","font/woff2")}") format("woff2")}
      body{margin:0;overflow:hidden;background:radial-gradient(ellipse at 63% -28%,#56595d 0,#1b1c20 48%,#070709 90%);height:1080px;color:#fff;font-family:Inter,sans-serif}
      header,footer{position:absolute;left:48px;right:48px;display:flex;align-items:center}
      header{top:26px;gap:12px;font-size:30px;font-weight:580;letter-spacing:-1.6px}
      header img{width:41px;height:41px}
      header span{font-size:23px;color:#bbbcc1;font-weight:450;letter-spacing:-.7px}
      strong{margin-left:auto;font-size:25px;letter-spacing:-.65px;font-weight:500}
      main{position:absolute;inset:0;perspective:3200px}
      .screen{position:absolute;left:294px;top:108px;width:1332px;height:864px;opacity:0;border-radius:35px;
        box-shadow:0 40px 58px #000b,0 4px 7px #0007;will-change:transform,opacity}
      footer{bottom:29px;gap:12px;color:#bfc0c6;font-size:17px;letter-spacing:.14em}
      small{margin-left:auto;font-size:16px;letter-spacing:.18em}
      i{height:3px;width:65px;background:#ffffff33;border-radius:4px;overflow:hidden}
      i::after{content:"";display:block;width:100%;height:100%;background:#fafafa;transform-origin:left;transform:scaleX(var(--progress,0))}
    </style><main>${panels.join("")}</main>
    <header><img src="${await asset("assets/silune/mark.svg","image/svg+xml")}">Silune <span>1.0</span><strong></strong></header>
    <footer>${shots.map(()=>"<i></i>").join("")}<small>WINDOWS &nbsp; / &nbsp; DEMO</small></footer>`);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map(img => img.decode()));
    });
    const labels = shots.map(s => s.title);
    for (let frame = 0; frame < boundaries.at(-1); frame++) {
      await page.evaluate(({frame, boundaries, labels}) => {
        const clamp = x => Math.max(0, Math.min(1, x));
        const smooth = x => (1 - Math.cos(Math.PI * clamp(x))) / 2;
        const current = boundaries.findIndex(n => n > frame) - 1;
        const title = document.querySelector("strong");
        title.textContent = labels[current];
        const fromCut = frame - boundaries[current];
        const toCut = boundaries[current+1] - frame;
        title.style.opacity = smooth(Math.min(fromCut, current === labels.length - 1 ? 12 : toCut) / 12);
        // Keep the first fast pull-back unobstructed. Later moves have enough
        // headroom for the title and the progress markers from the start.
        for (const el of document.querySelectorAll("header,footer")) {
          el.style.opacity = smooth((frame - 65) / 26);
        }
        document.querySelectorAll("i").forEach((el,i) => {
          const time = (frame - boundaries[i]) / (boundaries[i+1] - boundaries[i] - 1);
          el.style.setProperty("--progress",clamp(time));
        });
        document.querySelectorAll(".screen").forEach((el,i) => {
          const start = boundaries[i], end = boundaries[i+1];
          const enter = i === 0 ? 1 : smooth((frame - start + 8) / 16);
          const leave = i === labels.length - 1 ? 0 : smooth((frame - end + 8) / 16);
          // The incoming screen always composites over a full-opacity outgoing
          // screen. Fading both simultaneously causes a dip to black at cuts.
          el.style.opacity = leave === 1 ? 0 : enter;
          if (!enter || leave === 1) return;
          const direction = i % 2 ? -1 : 1;
          const travel = 1 - smooth((frame - start + 10) / (end - start - 9));
          const yaw = direction * (-(i ? 9 : 13) * travel + leave * 9);
          const x = direction * (-58 * travel - 125 * (1 - enter) + 115 * leave);
          const z = (i ? 170 : 880) * travel - 250 * leave;
          el.style.transform = "translate3d(" + x + "px,0," + z + "px) rotateY(" + yaw +
            "deg) rotateX(" + (3 * travel) + "deg)";
        });
      }, {frame,boundaries,labels});
      const bytes=await page.screenshot({type:"jpeg",quality:96});
      if(!encoder.stdin.write(bytes)) await once(encoder.stdin, "drain");
      if(frame%120===0) console.log("Frame",frame,"/",boundaries.at(-1));
    }
    encoder.stdin.end();
    const [code] = await done;
    if (code !== 0) throw new Error("Film encoder failed: "+code);
    await page.close();
    await rename(temporary,output);
  } finally {
    if (!encoder.stdin.writableEnded) encoder.stdin.destroy();
    await done;
    await rm(temporary, {force:true});
  }
}
