// Exercise the real embedded editor with an in-memory WebView bridge. No
// system settings, configuration files or device connections are involved.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(
  process.env.SILUNE_PLAYWRIGHT || "playwright",
);
if (!process.argv[2]) throw Error("Provide the export_ui_fixture JSON file");
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
});
try {
  const page = await browser.newPage({
    locale: "ru-RU",
    offline: true,
    reducedMotion: "no-preference",
    viewport: { width: 1100, height: 740 },
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.addInitScript((fixture) => {
    const monitors = [1, 2, 3].map((index) => ({
      index, name: "Дисплей " + index, width: 1920, height: 1080,
    }));
    const state = {
      paused: true, connected: false, sound: true, autostart: false,
      checked: false, connection: 1, revision: 1,
    };
    const host = (window.testHost = { state, imports: [], prefs: {} });
    let listen;
    window.chrome.webview = {
      addEventListener(type, cb) {
        if (type === "message") listen = cb;
      },
      postMessage(req) {
        const reply = (data) => {
          const message = structuredClone({ seq: req.seq, data });
          queueMicrotask(() => listen({ data: message }));
        };
        switch (req.action) {
          case "init":
            return reply({
              ...fixture, firstRun: true, prefs: host.prefs, state,
              monitors, pictures: { logo: "", mouse: "", monitor: "" },
            });
          case "devices": return reply({ mice: [], monitors });
          case "monitors": return reply({ monitors });
          case "preferences":
            host.prefs = req.prefs;
            return reply(host.prefs);
          case "sound":
          case "autostart":
            state[req.action] = req.enabled;
            return reply({ enabled: req.enabled });
          case "state":
            state.revision++;
            return reply(state);
          case "labLoad": return reply([]);
          case "workspaceLoad": return reply(null);
          case "profiles": return reply({ presets: [], revisions: [], limit: 9 });
          case "presetImport":
            if (!req.name)
              return reply({ edits: { monitor: 2 }, changes: [], skipped: ["ui_theme"] });
            host.imports.push(req);
            return reply({ presets: [req.name], revisions: [], limit: 9 });
          case "reload":
            host.resume = () => reply({ values: state.values });
            return;
          case "save":
            host.save = req;
            return reply({ values: { ...fixture.values, ...req.edits }, applied: {} });
          default: return reply({});
        }
      },
    };
  }, fixture);
  const nav = (i) => page.locator('nav [data-section="' + i + '"]').click();
  const button = (name) => page.getByRole("button", { name, exact: true });
  const toggle = (name, checked) => page.getByRole("switch", { name, checked, exact: true });
  await page.goto(new URL("./silune.html", import.meta.url).href);
  await button("Пропустить").click();
  await page.waitForFunction(() => window.testHost.prefs.onboarded);
  assert.equal(await page.evaluate(() => window.testHost.prefs.lang), "auto");

  await nav(7);
  const startup = "Запускать вместе с Windows";
  await toggle(startup, false).click();
  await toggle(startup, true).waitFor();
  await nav(0);
  await nav(7);
  await toggle(startup, true).waitFor();
  await page.evaluate(() => { window.testHost.state.sound = false; });
  await toggle("Звуки", false).waitFor();
  console.log("Language mode, persistent autostart and tray updates OK");

  await toggle("Уменьшить движение", false).click();
  for (const setting of ["application", "system"]) {
    if (setting === "system") {
      await nav(7);
      await toggle("Уменьшить движение", true).click();
      await page.emulateMedia({ reducedMotion: "reduce" });
    }
    await nav(8);
    await page.locator(".lab-tabs").getByText("Экран", { exact: true }).click();
    await button("Движение").click();
    const bar = page.locator(".lab-swatch > i").first();
    assert.equal(await bar.evaluate((el) => el.getAnimations().length), 0);
    await button("Пуск").click();
    const x = await bar.evaluate((el) => el.getBoundingClientRect().x);
    await page.waitForFunction((x) => {
      const current = document.querySelector(".lab-swatch > i").getBoundingClientRect().x;
      return Math.abs(x - current) > 10;
    }, x);
    await page.locator(".lab-panel").getByText("Пауза", { exact: true }).click();
    assert.equal(await bar.evaluate((el) => el.getAnimations().length), 0);
  }
  console.log("Manual screen sweep with both reduced-motion settings OK");

  await nav(4);
  await page.getByLabel("Название набора").fill("Test");
  await page.getByLabel("JSON набора").fill("{}");
  await button("Импортировать").click();
  await page.locator("dialog[open]").getByText("Поля вне редактора").click();
  await page.getByText("ui_theme", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await page.evaluate(() => window.testHost.imports.length), 0);
  await button("Импортировать").click();
  await button("Сохранить набор").click();
  await page.waitForFunction(() => window.testHost.imports.length === 1);
  assert.equal(await page.evaluate(() => window.testHost.imports[0].name), "Test");
  console.log("Import preview, cancellation and explicit confirmation OK");

  await nav(1);
  const select = page.locator("#monitor");
  assert.equal(await select.inputValue(), "1");
  await page.evaluate((values) => {
    window.testHost.state.values = { ...values, monitor: 2 };
  }, fixture.values);
  await page.waitForFunction(() => !!window.testHost.resume);
  await select.selectOption("3");
  await page.locator("button.dirty").waitFor();
  await page.evaluate(() => window.testHost.resume());
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => !!window.testHost.save);
  const saved = await page.evaluate(() => window.testHost.save);
  assert.equal(saved.original.monitor, 1);
  assert.equal(saved.edits.monitor, 3);
  assert.deepEqual(errors, []);
  console.log("Save after delayed reload retains the displayed base OK");
} finally {
  await browser.close();
}
