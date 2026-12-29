// Test the production editor and bridge offline. All hardware and window
// operations are in-memory replies. No input leaves this headless browser.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import copy from "./locales/pixel.json" with { type: "json" };

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const logo = "data:image/svg+xml;base64," +
  (await readFile(new URL("../assets/silune/mark.svg", import.meta.url))).toString("base64");
const editor = process.argv[3] ? pathToFileURL(process.argv[3]) : new URL("./silune.html", import.meta.url);
const browser = await chromium.launch({
  headless: true, args: ["--mute-audio"], executablePath: process.env.SILUNE_CHROME || undefined,
});
const errors = [];

async function setup(lang) {
  const page = await browser.newPage({
    locale: lang, offline: true, viewport: { width: 1100, height: 740 }, reducedMotion: "reduce",
  });
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.addInitScript(({ fixture, lang, logo }) => {
    const conditions = { width: 5, height: 8, x: 960, y: 540, monitor: 1,
      rgb: "#FA64FA", tolerance: 70, captureFps: 120 };
    const state = {
      paused: false, standalone: false, connected: true, sound: false, autostart: false,
      checked: true, connection: 3, revision: 1, page: 8, firmware: 8, protocol: 5,
      armed: false, trigger: true, canResume: true, observation: "timeout", stop: true,
      pixel: { active: null, blocked: "inactive", last: null, conditions },
    };
    const monitors = [{ index: 1, name: "Display 1", width: 1920, height: 1080, hz: 120 }];
    const host = (window.sessionTest = { state, actions: [], refuse: true });
    let message;
    (window.chrome ??= {}).webview = {
      addEventListener(type, cb) { if (type === "message") message = cb; },
      postMessage(req) {
        if (!req.seq) return;
        const reply = (data, error) => {
          const envelope = structuredClone({ seq: req.seq, data, error });
          queueMicrotask(() => message({ data: envelope }));
        };
        switch (req.action) {
          case "init": return reply({
            ...fixture, firstRun: false, desktopOnly: true,
            prefs: { lang, onboarded: true, showTrigger:true, startTrigger:true, uiSounds: false, still: true },
            state, monitors, pictures: { logo, mouse: "", monitor: "" },
          });
          case "workspaceLoad": return reply(null);
          case "labLoad": return reply([]);
          case "devices": return reply({ mice: [], monitors });
          case "monitors": return reply({ monitors });
          case "state": return reply({ ...state, revision: ++state.revision });
          case "resumeSession":
            host.actions.push(req);
            if (host.refuse) return reply(null, "Отпустите кнопку активации и повторите проверку.");
            Object.assign(state, { observation: null, armed: true, canResume: false, stop: null });
            state.pixel.blocked = null;
            break;
          case "pixelStart":
            host.actions.push(req);
            state.pixel.active = req.seq;
            state.pixel.last = null;
            break;
          case "pixelCancel":
            host.actions.push(req);
            if (state.pixel.active === req.run) state.pixel.active = null;
            state.pixel.last = { outcome: "cancelled", conditions };
            break;
          default: return reply({});
        }
        reply({ ...state, revision: ++state.revision });
      },
    };
  }, { lang, fixture, logo });
  await page.goto(editor.href);
  await page.locator(".lab-tabs").getByText(copy[lang].tab, { exact: true }).click();
  return page;
}

async function shot(page, filename) {
  const dir = process.env.SILUNE_PIXEL_PREVIEW_DIR;
  if (dir) await page.screenshot({ path: join(dir, filename + ".png") });
}
try {
  for (const [lang, t] of Object.entries(copy)) {
    const page = await setup(lang);
    const notice = page.locator(".sessionNotice");
    const resume = notice.locator("button");
    const primary = page.locator(".pixel-test .lab-primary");
    const result = page.locator(".pixel-result");
    assert.ok(await primary.isDisabled(), lang);
    assert.ok(await notice.isVisible());
    assert.match(await notice.textContent(), /3[.,]5/);
    if (lang === "ru") {
      await shot(page, "observation");
      await page.evaluate(() => {
        Object.assign(window.sessionTest.state, { stop: false, canResume: false, connected: false });
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await notice.getByText(/STOP не подтверждён/).waitFor();
      assert.equal(await resume.count(), 0);
      await page.evaluate(() => {
        Object.assign(window.sessionTest.state, { stop: true, canResume: true, connected: true });
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await resume.click();
      await page.getByText("Отпустите кнопку активации и повторите проверку.", { exact: true }).waitFor();
      assert.ok(await primary.isDisabled());
    }
    await page.evaluate(() => { window.sessionTest.refuse = false; });
    await resume.click();
    await notice.waitFor({ state: "detached" });
    assert.ok(await primary.isEnabled());
    assert.match(await primary.textContent(), new RegExp(t.launch));
    await primary.click();
    await page.getByRole("button", { name: t.cancel, exact: true }).waitFor();
    await primary.click();
    await result.getByText(t.cancelled, { exact: true }).waitFor();
    await primary.click();
    await page.getByRole("button", { name: t.cancel, exact: true }).waitFor();
    const [recover, start, cancel, repeat] = await page.evaluate(() => window.sessionTest.actions.slice(-4));
    assert.deepEqual([recover.action, start.action, cancel.action, repeat.action],
      ["resumeSession", "pixelStart", "pixelCancel", "pixelStart"]);
    assert.ok([recover, start, repeat].every((r) => r.confirmed && r.connection === 3));
    assert.equal(start.lang, lang);
    assert.equal(cancel.run, start.seq);
    await page.evaluate(() => {
      const { pixel } = window.sessionTest.state;
      pixel.active = null;
      pixel.last = {
        outcome: "pass", clicks: [0, 0, 12, 0, 12, 0], falseClicks: 0, firstMs: [10, 9],
        interval: { count: 22, meanMs: 103.05, minMs: 101, maxMs: 106 },
        frames: [105, 98, 124, 101, 124, 101], invalid: [0, 0, 0, 0, 0, 0],
        removals: [
          { lastClickMs: -16, clearSentMs: 0, firstBlankMs: 12, staleFrames: 1, queueMs: 0 },
          { lastClickMs: -18, clearSentMs: 1, firstBlankMs: 9, staleFrames: 0, queueMs: 2 },
        ],
        conditions: structuredClone(pixel.conditions),
      };
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await result.getByText(t.pass, { exact: true }).waitFor();
    assert.deepEqual(await result.locator("tbody td:last-child").allTextContents(), ["0","0","12","0","12","0"]);
    assert.match(await result.locator("dd").nth(1).textContent(), /103[.,]05/);
    const timing = result.locator(".pixel-timing");
    const timeline = timing.locator("summary");
    assert.match(await timeline.innerText(), /[−-]16.*[−-]18/s);
    await timeline.focus();
    await page.keyboard.press("Enter");
    await timing.locator("dl").waitFor();
    assert.match(await timing.innerText(), /12.*9/s);
    assert.ok((await timing.innerText()).includes(t.clearSent));
    await page.setViewportSize({ width: 480, height: 640 });
    assert.ok(await timing.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), lang);
    await timeline.click();
    await timing.locator("dl").waitFor({ state: "hidden" });
    if (lang === "ru") {
      await page.getByText("Плата и мышь проверены. Сеанс возобновлён.", {exact: true}).waitFor({state: "hidden"});
      await page.setViewportSize({ width: 1200, height: 990 });
      await page.mouse.move(5, 5);
      await timeline.evaluate((el) => el.blur());
      await result.scrollIntoViewIfNeeded();
      await shot(page, "pixel-results");
      await timeline.click();
      await timing.locator("dl").waitFor();
      await page.mouse.move(5, 5);
      await result.scrollIntoViewIfNeeded();
      await shot(page, "pixel-detail");
      await timeline.click();
      await page.evaluate(() => {
        const { pixel } = window.sessionTest.state;
        pixel.conditions.x = 967;
        pixel.blocked = "gate";
        pixel.last.outcome = "falseClicks";
        pixel.last.clicks[1] = 1;
        pixel.last.clicks[5] = 1;
        pixel.last.falseClicks = 2;
        pixel.last.removals[0].lastClickMs = 0;
        pixel.last.removals[1].lastClickMs = 13;
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await result.locator("h2").filter({ hasText: t.falseClicks }).waitFor();
      assert.ok(await primary.isDisabled());
      assert.match(await result.locator(".pixel-spec").innerText(), /960/);
      assert.match(await page.locator(".pixel-spec").first().innerText(), /967/);
      assert.match(await result.locator("tbody tr").nth(1).innerText(), /! 1/);
      assert.match(await timeline.innerText(), /<1 мс до.*\+13/s);
      assert.doesNotMatch(await timeline.innerText(), /[+−]0 мс/);
      await timing.locator("dl").waitFor();
      await shot(page, "pixel-late");
    }
    await page.setViewportSize({ width: 480, height: 640 });
    // Both events share a millisecond with the phase transition. Only
    // the click received during the second blank phase is a false click.
    await page.evaluate(() => {
      const { last } = window.sessionTest.state.pixel;
      last.clicks = [0, 0, 12, 0, 12, 1];
      last.outcome = "falseClicks";
      last.falseClicks = 1;
      last.removals.forEach((r) => { r.lastClickMs = 0; });
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await timeline.getByText(t.justBefore + " / " + t.justAfter, { exact: true }).waitFor({ timeout: 3000 });
    assert.match(await result.locator("tbody tr").nth(5).innerText(), /! 1/);
    assert.ok(await timing.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), lang);
    assert.ok(await page.locator(".silune-lab").evaluate((el) => el.scrollWidth <= el.clientWidth + 1), lang);
    await page.close();
  }
  assert.deepEqual(errors, []);
  console.log("Session stop, explicit recovery, pixel start/cancel/result and narrow layouts OK in " +
    Object.keys(copy).length + " languages");
} finally {
  await browser.close();
}
