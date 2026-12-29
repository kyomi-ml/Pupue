// Compare the checked-in editor from the 6.0.0 tag with the local bundle.
// The in-memory host returns one synthetic profile and the same art in both.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { cpus, release } from "node:os";
import { summarizeFrames } from "./performance-core.mjs";

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const root = new URL("../", import.meta.url);
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const repeats = Number(process.argv[3] || 3);
assert.ok(Number.isInteger(repeats) && repeats > 0 && repeats <= 20);
async function image(name, mime = "image/png") {
  const file = await readFile(new URL("assets/silune/" + name, root));
  return "data:" + mime + ";base64," + file.toString("base64");
}
fixture.pictures = {
  logo: await image("mark.svg", "image/svg+xml"),
  mouse: await image("ulx.png"), monitor: await image("zowie.png"),
};
const editors = {
  "6.0.0": execFileSync("git", ["show", "v0.6.0:frontend/silune.html"], {
    cwd: root, encoding: "utf8", maxBuffer: 3_000_000,
  }),
  candidate: await readFile(new URL("./silune.html", import.meta.url), "utf8"),
};
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
  args: ["--disable-gpu-rasterization"],
});
const viewport = { width: 1100, height: 740 };
console.log(JSON.stringify({ chrome: browser.version(), os: release(), cpu: cpus()[0].model, viewport, repeats }));
try {
  for (let run = 1; run <= repeats; run++) {
    for (const dpr of [1, 1.25, 1.5]) {
      const versions = Object.entries(editors);
      if (run % 2 === 0) versions.reverse();
      for (const [version, html] of versions) {
        const page = await browser.newPage({
          locale: "ru-RU", reducedMotion: "no-preference",
          viewport, offline: true, deviceScaleFactor: dpr,
        });
        page.setDefaultTimeout(5000);
        const errors = [];
        page.on("pageerror", (e) => errors.push(e.message));
        const url = "https://silune.invalid/editor";
        await page.route(url, (route) => route.fulfill({ contentType: "text/html; charset=utf-8", body: html }));
        await page.addInitScript((fixture) => {
          const state = { standalone: true, checked: false, connected: false, paused: true, trigger: false };
          const monitors = [{ index: 1, name: "Дисплей 1", width: 1920, height: 1080 }];
          let receive;
          (window.chrome ??= {}).webview = {
            addEventListener(_, cb) { receive = cb; },
            postMessage({ seq, action, prefs }) {
              const reply = (data) => queueMicrotask(() => receive({ data: { seq, data } }));
              switch (action) {
                case "init": return reply({ ...fixture, state, monitors, desktopOnly: true,
                  firstRun: false, prefs: { lang: "ru" } });
                case "devices": case "monitors": return reply({ monitors, mice: [] });
                case "state": return reply(state);
                case "preferences": return reply(prefs);
                default: return reply(null);
              }
            },
          };
          const metrics = window.timing = { opening: [], intervals: [], latencies: [] };
          const ready = new MutationObserver(() => {
            if (!document.querySelector(".overview")) return;
            ready.disconnect();
            requestAnimationFrame(() => {
              metrics.opening.push(performance.now());
              requestAnimationFrame(() => metrics.opening.push(performance.now()));
            });
          });
          ready.observe(document, { childList: true, subtree: true });
          document.addEventListener("pointerdown", (e) => {
            if (!metrics.active) return;
            const start = e.timeStamp;
            requestAnimationFrame(() => metrics.latencies.push(performance.now() - start));
          }, true);
        }, fixture);
        await page.goto(url);
        await page.waitForFunction(() => window.timing.opening.length === 2);
        await page.evaluate(async () => {
          await document.fonts.ready;
          await Promise.all([...document.images].map((image) => image.decode()));
        });
        const session = await page.context().newCDPSession(page);
        await session.send("Performance.enable");
        async function sampleBackground(animated) {
          await page.waitForTimeout(380);
          const count = await page.evaluate(() => (document.querySelector(".wave") || document.querySelector(".hub-progress")).getAnimations({ subtree: true }).length);
          assert.equal(count > 0, animated);
          async function metrics() {
            const { metrics } = await session.send("Performance.getMetrics");
            return Object.fromEntries(metrics.map((m) => [m.name, m.value]));
          }
          const start = await metrics();
          await page.waitForTimeout(1000);
          const end = await metrics();
          return 1000 * (end.TaskDuration - start.TaskDuration) / (end.Timestamp - start.Timestamp);
        }
        const background = await sampleBackground(true);
        const nav = (i) => page.locator('nav [data-section="' + i + '"]');
        const points = [];
        for (const i of [0, 1]) {
          const rect = await nav(i).boundingBox();
          points.push([rect.x + rect.width / 2, rect.y + rect.height / 2]);
        }
        await page.evaluate(() => {
          const timing = window.timing;
          timing.active = true;
          let previous;
          function frame(now) {
            if (!timing.active) return;
            if (previous != null) timing.intervals.push(now - previous);
            previous = now;
            requestAnimationFrame(frame);
          }
          requestAnimationFrame(frame);
        });
        for (let i = 0; i < 12; i++) {
          await page.mouse.click(...points[1 - i % 2]);
          await page.waitForTimeout(70);
        }
        await page.waitForTimeout(320);
        const { opening, intervals, latencies, fcp } = await page.evaluate(() => {
          window.timing.active = false;
          return { ...window.timing, fcp: performance.getEntriesByName("first-contentful-paint")[0]?.startTime };
        });
        assert.ok(fcp > 0);
        assert.equal(latencies.length, 12);
        await page.locator(".overview").waitFor();
        await nav(7).click();
        await page.getByRole("switch", { name: "Остановить фоновую волну", exact: true }).click();
        await nav(0).click();
        const paused = await sampleBackground(false);
        assert.deepEqual(errors, []);
        console.log(JSON.stringify({
          version, run, dpr, opening, fcp, background, paused,
          frames: summarizeFrames(intervals), input: summarizeFrames(latencies),
        }));
        await page.close();
      }
    }
  }
} finally {
  await browser.close();
}
