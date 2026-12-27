// node scripts/capture_silune_7.mjs <export_ui_fixture JSON>
// Offline screenshots of the embedded desktop editor, using synthetic data.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFile, writeFile } from "node:fs/promises";

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const root = new URL("../", import.meta.url);
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const dataUri = async (name, type = "image/png") => "data:" + type + ";base64," +
  (await readFile(new URL("assets/silune/" + name, root))).toString("base64");
const pictures = {
  logo: await dataUri("mark.svg", "image/svg+xml"),
  mouse: await dataUri("ulx.png"),
  monitor: await dataUri("zowie.png"),
};
const browser = await chromium.launch({ executablePath: process.env.SILUNE_CHROME || undefined });
try {
  const page = await browser.newPage({
    locale: "ru-RU", timezoneId: "UTC", viewport: { width: 888, height: 568 },
    deviceScaleFactor: 3, offline: true,
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(7500);
  await page.addInitScript(({ schema, values, pictures }) => {
    const state = {
      standalone: true, checked: false, connected: false, trigger: false, paused: true,
      sound: true, autostart: false, lastProbe: null,
    };
    const monitors = [{ index: 1, name: "Дисплей 1", width: 2560, height: 1440, hz: 144 }];
    const labels = [
      { name: "Студия", folder: "Работа", tags: "Основной", starred: true, icon: 2 },
      { name: "Ноутбук", folder: "В дороге", tags: "Компактный", icon: 3 },
      { name: "Второй экран", folder: "Работа", tags: "Дополнительный", icon: 1 },
      { name: "Проектор", folder: "Работа", tags: "Презентации", icon: 0 },
      { name: "Дома", folder: "Личное", tags: "Вечер", icon: 4 },
      { name: "Телевизор", folder: "Личное", tags: "Гостиная", icon: 5 },
    ];
    const prefs = { lang: "ru", onboarded: true, transparency: 85, uiSounds: true, soundVolume: 40 };
    HTMLMediaElement.prototype.play = () => Promise.resolve();
    let receive;
    window.chrome.webview = {
      addEventListener(type, cb) { if (type === "message") receive = cb; },
      postMessage({ seq, action, key, operation }) {
        const reply = (data) => queueMicrotask(() => receive({ data: { seq, data } }));
        switch (action) {
          case "init": return reply({
            schema, values, pictures, state, monitors, prefs, version: "7.0.0",
            desktopOnly: true, profileName: labels[0].name, firstRun: false,
          });
          case "workspaceLoad": return reply(key === "library" ? labels : null);
          case "preferences": return reply({});
          case "profiles": return reply({
            presets: labels.map((x) => x.name), revisions: [], limit: 9, profileName: labels[0].name,
          });
          case "vault": if (operation === "list") return reply({ copies: [] }); break;
          case "devices": return reply({ mice: [], monitors });
          case "monitors": return reply({ monitors });
          case "state": return reply(state);
          case "labLoad": return reply([]);
        }
        throw new Error("Unexpected editor action " + action);
      },
    };
  }, { schema: fixture.schema, values: fixture.values, pictures });
  await page.goto(new URL("frontend/silune.html", root).href);
  await page.locator(".overview").waitFor();
  assert.equal(await page.locator('nav [data-section="6"]').count(), 0);
  // Match the native rounded window mask used by compare_silune.mjs.
  await page.addStyleTag({ content: "body { clip-path: inset(0 round var(--window-radius)); }" });
  const captures = new Map();
  const nav = (i) => page.locator('nav [data-section="' + i + '"]').click();
  async function capture(name) {
    await page.mouse.move(0, 0);
    await page.waitForTimeout(420);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((image) => image.decode()));
    });
    assert.equal(await page.locator('[role="alert"], dialog[open], .notice').count(), 0);
    assert.deepEqual(errors, []);
    const png = await page.screenshot({ animations: "disabled", omitBackground: true });
    assert.equal(png.readUInt32BE(16), 2664);
    assert.equal(png.readUInt32BE(20), 1704);
    captures.set(name, png);
  }
  await capture("overview");
  await nav(7);
  const scale = page.locator("#ui-scale");
  await scale.waitFor();
  await capture("settings");
  await scale.selectOption("90");
  await nav(4);
  await page.locator(".presetText").nth(5).waitFor();
  await capture("profiles");
  await nav(7);
  await scale.selectOption("100");
  await nav(0);
  await page.getByRole("button", { name: "Проверить мышь за 15 с" }).click();
  const pad = page.locator(".lab-pad[data-active]");
  await pad.waitFor();
  const { x, y, width, height } = await pad.boundingBox();
  // Playwright drives a continuous motion sample in the isolated browser.
  // Its event timings are illustrative and do not describe a hardware device.
  const clicks = ["left", "right", "middle", "left", "right", "left"];
  let clicked = 0;
  const start = performance.now();
  while (performance.now() - start < 14300) {
    const t = (performance.now() - start) / 14300;
    const angle = 2 * Math.PI * (2 * t - .23);
    const px = x + width * (.50 + .45 * Math.sin(angle));
    const py = y + height * (.50 + .33 * Math.sin(2 * angle + .26 * t) + .04 * Math.cos(5 * angle));
    await page.mouse.move(px, py);
    if (clicked < clicks.length && t > (clicked + 1) / 7) {
      await page.mouse.click(px, py, { button: clicks[clicked++] });
      await page.mouse.wheel(0, clicked % 2 ? 80 : -80);
    }
  }
  await pad.waitFor({ state: "detached" });
  await page.locator(".lab-result").waitFor();
  await capture("lab");
  for (const [name, data] of captures) {
    await writeFile(new URL("media/" + name + "-7.png", root), data);
    console.log(name, data.byteLength);
  }
} finally {
  await browser.close();
}
