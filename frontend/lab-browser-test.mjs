// Exercise the embedded editor against isolated in-memory reports and displays.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { validReport } from "./lab-core.mjs";

const { chromium } = createRequire(import.meta.url)(
  process.env.SILUNE_PLAYWRIGHT || "playwright",
);
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const editor = process.argv[3] ? pathToFileURL(process.argv[3]) : new URL("./silune.html", import.meta.url);
const browser = await chromium.launch({ executablePath: process.env.SILUNE_CHROME || undefined });
try {
  const page = await browser.newPage({
    locale: "ru-RU", offline: true, viewport: { width: 1100, height: 740 },
    reducedMotion: "reduce",
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.addInitScript((fixture) => {
    const state = {
      paused: true, standalone: true, connected: false, sound: false, autostart: false,
      checked: false, connection: 1, revision: 1,
    };
    const monitors = [1, 2].map((index) => ({
      index, name: "Дисплей " + index, width: 1920, height: 1080, hz: 120,
    }));
    const host = (window.labHost = { reports: [], switches: [], stale: false });
    let message;
    (window.chrome ??= {}).webview = {
      addEventListener(type, cb) {
        if (type === "message") message = cb;
      },
      postMessage(req) {
        if (!req.seq) return;
        const reply = (data, error) => {
          const envelope = structuredClone({ seq: req.seq, data, error });
          queueMicrotask(() => message({ data: envelope }));
        };
        switch (req.action) {
          case "init": return reply({
            ...fixture, firstRun: false, prefs: { lang: "ru", onboarded: true, showTrigger:true },
            state, monitors, pictures: { logo: "", mouse: "", monitor: "" },
          });
          case "state": return reply({ ...state, revision: ++state.revision });
          case "workspaceLoad": return reply(null);
          case "devices": return reply({ mice: [], monitors });
          case "monitors": return reply({ monitors });
          case "labLoad": return reply(host.reports);
          case "labSave":
            if (host.stale || JSON.stringify(req.expected) !== JSON.stringify(host.reports))
              return reply(null, "History changed");
            host.reports = structuredClone(req.reports);
            return reply({ saved: host.reports.length });
          case "labDisplay":
            host.switches.push([req.index, req.width, req.height]);
            return reply({ active: true });
          case "labRestore":
            host.switches.push(null);
            return reply({ active: false });
          default: return reply({});
        }
      },
    };
  }, fixture);
  await page.goto(editor.href);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const tab = (name) => page.locator(".lab-tabs").getByText(name, { exact: true }).click();
  const pad = page.locator(".lab-pad[data-active]");
  const saved = () => page.evaluate(() => window.labHost.reports);
  async function exercise() {
    await pad.waitFor();
    const { x, y, width, height } = await pad.boundingBox();
    const center = [x + width / 2, y + height / 2];
    await page.mouse.move(...center);
    for (const button of ["left", "right", "middle"])
      await page.mouse.click(...center, { button });
    await page.mouse.wheel(0, 100);
    await page.mouse.move(x + width * 0.8, y + height * 0.6, { steps: 10 });
  }
  await page.locator('nav [data-section="1"]').click();
  await button("Проверить мышь за 15 с").click();
  await exercise();
  await pad.waitFor({ state: "detached", timeout: 18000 });
  await button("Сохранить последний").click();
  await page.waitForFunction(() => window.labHost.reports.length === 1);
  const [first] = await saved();
  assert.ok(validReport(first));
  assert.equal(first.duration, 15000);
  assert.equal(first.conditions.ended, "timeout");
  assert.ok(first.moves > 0 && first.buttons.slice(0, 3).every(([count]) => count === 1));
  assert.equal(first.wheel[1], 1);
  await page.getByRole("combobox", { name: "Мышь", exact: true }).selectOption("2");
  await button("Начать").click();
  await exercise();
  await page.keyboard.press("Escape");
  await button("Открыть отчёт").click();
  const selects = page.locator(".lab-panel").first().locator("select");
  await selects.nth(1).selectOption(String(first.created));
  await button("Поменять местами").click();
  assert.equal(await selects.first().inputValue(), String(first.created));
  await page.getByText("Что будет скрыто", { exact: true }).click();
  await page.locator(".lab-preview").getByText(/Мышь 2/).waitFor();
  async function download(ext) {
    const result = page.waitForEvent("download");
    await button(ext).click();
    const file = await result;
    assert.equal(file.suggestedFilename(), "Silune-Lab." + ext.toLowerCase());
    return readFile(await file.path());
  }
  const redacted = JSON.parse(await download("JSON")).rows;
  assert.equal(redacted.length, 2);
  assert.equal(redacted[1].ended, "stopped");
  assert.equal(redacted[1].comparable, false);
  assert.ok(!("mouse_slot" in redacted[0]));
  assert.doesNotMatch((await download("CSV")).toString(), /started_unix|mouse_slot|trace/);
  const png = await download("PNG");
  assert.equal(png.readUInt32BE(16), 1600);
  assert.equal(png.readUInt32BE(20), 1500);
  assert.equal((await download("PDF")).toString("ascii", 0, 8), "%PDF-1.4");
  await page.getByRole("switch", { name: "Приватный экспорт" }).click();
  const local = JSON.parse(await download("JSON")).rows;
  assert.deepEqual(local.map((r) => r.mouse_slot), [1, 2]);
  assert.equal(local[0].started_unix_ms, first.created);
  await page.evaluate(() => { window.labHost.stale = true; });
  await button("Сохранить последний").click();
  await button("Повторить").click();
  assert.equal((await saved()).length, 1);
  await page.evaluate(() => { window.labHost.stale = false; });
  await button("Сохранить последний").click();
  await page.waitForFunction(() => window.labHost.reports.length === 2);
  console.log("Lab quick test, trusted input, saved history, A/B, private and opt-in exports OK");
  await tab("Экран");
  await button("Движение").click();
  await page.getByRole("combobox", { name: "Скорость" }).selectOption("960");
  await button("Пуск").click();
  const stripe = page.locator(".lab-stripe").first();
  const previous = await stripe.evaluate((el) => el.getBoundingClientRect().x);
  await page.waitForFunction((previous) =>
    Math.abs(document.querySelector(".lab-stripe").getBoundingClientRect().x - previous) > 10, previous);
  await button("Пауза").click();
  await button("Пропуск кадров").click();
  await page.locator(".lab-row label select").selectOption("2");
  await page.locator(".lab-panel .lab-primary").click();
  const dialog = page.locator("dialog.lab-screen[open]");
  await dialog.waitFor();
  await page.keyboard.press("Space");
  await page.waitForFunction(() => document.querySelector("dialog .lab-tile").style.transform !== "");
  const bounds = await dialog.boundingBox();
  assert.equal(Math.round(bounds.width), 1100);
  assert.equal(Math.round(bounds.height), 740);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "detached" });
  await page.waitForFunction(() => window.labHost.switches.length === 2);
  assert.deepEqual(await page.evaluate(() => window.labHost.switches), [[2, 1920, 1080], null]);
  await page.setViewportSize({ width: 480, height: 640 });
  for (const name of ["Мышь", "Экран", "Отчёты", "Пиксель"]) {
    await tab(name);
    assert.equal(await page.locator(".silune-lab").evaluate((el) => el.scrollWidth <= el.clientWidth + 1), true, name);
  }
  assert.ok(await button("Запустить проверку").isDisabled());
  assert.deepEqual(errors, []);
  console.log("Lab manual motion, display request, frame pattern, restore and narrow layout OK");
} finally {
  await browser.close();
}
