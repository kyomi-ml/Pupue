// node scripts/capture_silune_7.mjs <export_ui_fixture JSON>
// Offline screenshots of the embedded desktop editor, using synthetic data.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFile, writeFile } from "node:fs/promises";

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const root = new URL("../", import.meta.url);
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const cargo = await readFile(new URL("Cargo.toml", root), "utf8");
const version = cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
assert.ok(version && fixture.version === version, "Export a fresh UI fixture for this build");
assert.equal(fixture.schema.length, 13);
assert.deepEqual(fixture.schema.map((field) => field.key).sort(), Object.keys(fixture.values).sort());
const dataUri = async (name, type = "image/png") => "data:" + type + ";base64," +
  (await readFile(new URL("assets/silune/" + name, root))).toString("base64");
const pictures = {
  logo: await dataUri("mark.svg", "image/svg+xml"),
  mouse: await dataUri("ulx.png"),
  monitor: await dataUri("zowie.png"),
};
const browser = await chromium.launch({
  headless: true, args: ["--mute-audio"], executablePath: process.env.SILUNE_CHROME || undefined,
});
const captures = new Map();
const errors = [];

async function openEditor(sample, width, height, deviceScaleFactor) {
  const page = await browser.newPage({
    locale: "ru-RU", timezoneId: "UTC", viewport: { width, height },
    deviceScaleFactor, offline: true, reducedMotion: "reduce",
  });
  page.on("pageerror", (error) => errors.push(error.message));
  page.setDefaultTimeout(7500);
  await page.addInitScript(({ schema, values, version, pictures, sample }) => {
    const observing = sample === "observation";
    const conditions = {
      width: values.zone_width, height: values.zone_height, x: 960, y: 540,
      monitor: 1, rgb: "#FA64FA", tolerance: values.color_tolerance, captureFps: 120,
    };
    const state = sample === "desktop" ? {
      standalone: true, checked: false, connected: false, trigger: false, paused: true,
      sound: true, autostart: false, lastProbe: null,
    } : {
      standalone: false, checked: true, connected: true, trigger: true, paused: false,
      sound: false, autostart: false, page: 8, firmware: 8, protocol: 5, stop: true,
      armed: !observing, canResume: observing, observation: observing ? "timeout" : null,
      pixel: {
        active: null, blocked: observing ? "inactive" : null, conditions,
        last: observing ? null : {
          outcome: "pass", clicks: [0, 0, 12, 0, 12, 0], falseClicks: 0, firstMs: [10, 9],
          interval: { count: 22, meanMs: 103.05, minMs: 101, maxMs: 106 },
          frames: [105, 98, 124, 101, 124, 101], invalid: [0, 0, 0, 0, 0, 0],
          removals: [
            { lastClickMs: -16, clearSentMs: 0, firstBlankMs: 12, staleFrames: 1, queueMs: 0 },
            { lastClickMs: -18, clearSentMs: 1, firstBlankMs: 9, staleFrames: 0, queueMs: 2 },
          ],
          conditions,
        },
      },
    };
    const monitors = [{ index: 1, name: "Дисплей 1", width: 1920, height: 1080, hz: 540 }];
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
            schema, values, pictures, state, monitors, prefs, version,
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
  }, { schema: fixture.schema, values: fixture.values, version, pictures, sample });
  await page.goto(new URL("frontend/silune.html", root).href);
  await page.locator('nav [data-section="0"]').waitFor();
  assert.deepEqual(
    await page.locator("nav [data-section]").evaluateAll((buttons) =>
      buttons.map((b) => Number(b.dataset.section))),
    [0, 8, 1, 4, 5, 7],
  );
  // Match the native rounded window mask used by compare_silune.mjs.
  await page.addStyleTag({ content: "body { clip-path: inset(0 round var(--window-radius)); }" });
  async function capture(name) {
    await page.mouse.move(0, 0);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((image) => image.decode()));
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    assert.equal(await page.locator('[role="alert"], dialog[open], .notice').count(), 0);
    assert.deepEqual(errors, []);
    const png = await page.screenshot({ animations: "disabled", omitBackground: true });
    assert.equal(png.readUInt32BE(16), width * deviceScaleFactor);
    assert.equal(png.readUInt32BE(20), height * deviceScaleFactor);
    captures.set(name, png);
  }
  return { page, capture };
}

try {
  const { page, capture } = await openEditor("desktop", 888, 568, 3);
  const nav = (i) => page.locator('nav [data-section="' + i + '"]').click();
  await page.locator(".overview").waitFor();
  assert.equal(await page.locator(".management .row").count(), 1);
  await capture("overview");
  await nav(1);
  await page.locator("#color_tolerance").waitFor();
  assert.equal(await page.locator(".tabs [role=radio]").count(), 3);
  await capture("trigger");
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
  // Synthetic input stays in this page. Fixed timestamps and event counts
  // keep the illustration independent of the capture machine's frame rate.
  const input = await page.context().newCDPSession(page);
  const origin = await page.evaluate(() => performance.timeOrigin + performance.now());
  const clicks = ["left", "right", "middle", "left", "right", "left"];
  for (let i = 0; i <= 700; i++) {
    const t = i / 700;
    const angle = 2 * Math.PI * (2 * t - .23);
    const point = {
      x: x + width * (.50 + .45 * Math.sin(angle)),
      y: y + height * (.50 + .33 * Math.sin(2 * angle + .26 * t) + .04 * Math.cos(5 * angle)),
      timestamp: (origin + i * 20) / 1000,
    };
    await input.send("Input.dispatchMouseEvent", { ...point, type: "mouseMoved" });
    if (i % 100 === 0 && i > 0 && i < 700) {
      const button = clicks[i / 100 - 1];
      for (const type of ["mousePressed", "mouseReleased"])
        await input.send("Input.dispatchMouseEvent", { ...point, type, button, clickCount: 1 });
      await input.send("Input.dispatchMouseEvent", {
        ...point, type: "mouseWheel", deltaX: 0, deltaY: i % 200 ? 80 : -80,
      });
    }
  }
  await input.detach();
  await pad.waitFor({ state: "detached", timeout: 16000 });
  await page.locator(".lab-result").waitFor();
  assert.deepEqual(await page.locator(".lab-metrics strong").allTextContents(), ["50", "701", "6", "0"]);
  assert.deepEqual(await page.locator(".lab-wheel b").allTextContents(), ["3", "3", "0", "0"]);
  await capture("lab");
  await page.close();

  for (const [name, width, height] of [["pixel", 1200, 990], ["observation", 1100, 740]]) {
    const sample = await openEditor(name, width, height, 1);
    await sample.page.locator(".lab-tabs").getByText("Пиксель", { exact: true }).click();
    await sample.page.locator(".pixel-test").waitFor();
    await sample.page.locator(name === "pixel" ? ".pixel-result" : ".sessionNotice").waitFor();
    await sample.capture(name);
    await sample.page.close();
  }
  for (const [name, data] of captures) {
    const file = new URL("media/" + name + "-7.png", root);
    const previous = await readFile(file).catch((error) => {
      if (error.code !== "ENOENT") throw error;
    });
    if (!previous?.equals(data)) await writeFile(file, data);
    console.log(name, data.byteLength);
  }
} finally {
  await browser.close();
}
