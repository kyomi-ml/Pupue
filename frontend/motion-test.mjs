// Exercise a local build.mjs preview with only synthetic data and native-size
// layout. Frame intervals come from Chromium rAF, not from panel scanout.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { summarizeFrames } from "./performance-core.mjs";

const { chromium } = createRequire(import.meta.url)(
  process.env.SILUNE_PLAYWRIGHT || "playwright",
);
if (!process.argv[2]) throw Error("Provide an offline preview from build.mjs");
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
  args: ["--disable-gpu-rasterization"],
});
try {
  for (const [width, height, dpr] of [[888, 575, 1], [1100, 740, 1.5]]) {
    const page = await browser.newPage({
      viewport: { width, height }, offline: true,
      deviceScaleFactor: dpr, reducedMotion: "no-preference",
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.setDefaultTimeout(5000);
    await page.addInitScript(()=>localStorage.setItem("silune.prefs",JSON.stringify({showTrigger:true})));
    await page.goto(pathToFileURL(process.argv[2]).href);
    await page.locator("body.preview nav").waitFor();
    await page.evaluate(async () => {
      document.body.classList.remove("preview");
      dispatchEvent(new Event("resize"));
      await document.fonts.ready;
      await Promise.all([...document.images].map((image) => image.decode()));
      const samples = { intervals: [], latencies: [] };
      let previous;
      const frame = (time) => {
        if (previous != null) samples.intervals.push(time - previous);
        previous = time;
        requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
      document.addEventListener("pointerdown", (e) => {
        const start = e.timeStamp;
        requestAnimationFrame(() => samples.latencies.push(performance.now() - start));
      }, true);
      window.readSamples = () => {
        const result = structuredClone(samples);
        samples.intervals.length = 0;
        samples.latencies.length = 0;
        return result;
      };
    });
    const item = (i) => page.locator('nav [data-section="' + i + '"]');
    const center = async (target) => {
      const r = await target.boundingBox();
      return [r.x + r.width / 2, r.y + r.height / 2];
    };
    const wait = (ms) => page.waitForTimeout(ms);
    await wait(500);
    await page.evaluate(() => window.readSamples());
    for (const i of [1, 0, 1, 7, 0, 7, 0, 7, 1]) {
      await page.mouse.click(...await center(item(i)));
      await wait(82);
    }
    const tabs = page.locator(".tabs > button");
    for (const index of [1, 2, 1, 0]) {
      await page.mouse.click(...await center(tabs.nth(index)));
      await wait(70);
    }
    const [x, y] = await center(item(1));
    const [toX, toY] = await center(item(7));
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(toX, toY, { steps: 12 });
    await page.mouse.up();
    await wait(300);
    assert.equal(await item(7).getAttribute("aria-current"), "page");
    const active = await page.evaluate(() => window.readSamples());
    await wait(1000);
    const settled = await page.evaluate(() => window.readSamples());
    const lens = await page.locator("nav > .indicator").boundingBox();
    const target = await item(7).boundingBox();
    for(const k of ["x","y","width","height"])assert(Math.abs(lens[k]-target[k])<1.1,"Indicator did not settle · "+k+" "+JSON.stringify({lens,target}));
    assert.deepEqual(errors, []);
    const summary = (values) => {
      const report = summarizeFrames(values);
      assert.ok(report && report.count > 5);
      return {
        count: report.count, p50: +report.p50.toFixed(2),
        p95: +report.p95.toFixed(2), over33ms: report.long,
        max: +Math.max(...values).toFixed(2),
      };
    };
    console.log(JSON.stringify({
      chrome: browser.version(), width, height, dpr,
      framesMs: summary(active.intervals),
      pointerToRafMs: summary(active.latencies),
      settledMs: summary(settled.intervals),
    }));
    await page.close();
  }
} finally {
  await browser.close();
}
