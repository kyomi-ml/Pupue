// Exercise the real embedded editor with an in-memory WebView bridge. No
// system settings, configuration files or device connections are involved.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { testModes } from "./browser-modes.mjs";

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
    const prefs = { showTrigger:true, recentCommands: ["page-2", "page-3", "field-aim_speed", "field-gate_button"] };
    const host = (window.testHost = { state, imports: [], prefs, played: [] });
    // Verify calls to the embedded UI audio clips without producing output.
    HTMLMediaElement.prototype.play = function () {
      host.played.push({ embedded: this.src.startsWith("data:audio/"), volume: this.volume });
      return Promise.resolve();
    };
    let listen;
    (window.chrome ??= {}).webview = {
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
          case "workspaceLoad": return reply(host[req.key] ?? null);
          case "workspaceSave":
            host[req.key] = req.record;
            return reply({ saved: true });
          case "profiles": return reply({ presets: ["Alpha", "Beta"], revisions: [
            { id: "latest", stamp: "2026-03-01T10:00:00Z" },
            { id: "previous", stamp: "2026-02-28T10:00:00Z" },
          ], limit: 9 });
          case "revisionRead": return reply({ edits: { zone_width: req.id === "latest" ? 7 : 6 }, skipped: [] });
          case "vault":
            if (req.operation === "list") return setTimeout(() => reply({ copies: [] }), 200);
            if (req.operation === "create") host.created = (host.created ?? 0) + 1;
            return reply({ copies: [] });
          case "presetRead":
            return reply({ edits: req.name === "Alpha" ? { monitor: 1, zone_width: 5 } : { monitor: 2, zone_width: 8 }, skipped: [] });
          case "doctor":
            return reply({ issues: [], rows: [], source: "journal", last_reply_age_s: 0.25 });
          case "performanceSample": return reply(null);
          case "sessions":
            if (host.failOnce) {
              host.failOnce = false;
              queueMicrotask(() => listen({ data: { seq: req.seq, error: "offline" } }));
              return;
            }
            if (host.pages) {
              const offset = req.offset ?? 0;
              host.offset = offset;
              return reply({
                offset, total: 101, skipped: offset ? 0 : 1,
                sessions: Array.from({ length: offset ? 1 : 99 }, (_, i) => ({ id: String(i + offset) })),
              });
            }
            return reply({ sessions: [], offset: 0, skipped: 0, total: 0 });
          case "presetImport":
            if (!req.name)
              return reply({ edits: { monitor: 2, zone_width: 9 }, changes: [], skipped: ["ui_theme"] });
            if (req.name === "Alpha") {
              queueMicrotask(() => listen({ data: { seq: req.seq, error:
                "Название уже занято, набор изменился или достигнут лимит в 9 наборов." } }));
              return;
            }
            host.imports.push(req);
            return reply({ presets: [req.name], revisions: [], limit: 9 });
          case "reload":
            host.resume = () => {
              delete host.resume;
              reply({ values: state.values });
            };
            return;
          case "save":
            host.save = req;
            if (host.delaySave) {
              host.delaySave = false;
              host.finishSave = () => {
                state.values = { ...req.original, ...req.edits };
                reply({ values: state.values, applied: { status: "OK" } });
              };
              return;
            }
            if (host.conflict && !req.resolutions.length)
              return reply({ conflicts: [
                { key: "zone_width", base: 6, disk: 10, draft: 9 },
                { key: "zone_height", base: 5, disk: 11, draft: 12 },
              ] });
            state.values = { ...state.values, ...req.original, ...req.edits };
            return reply({ values: state.values, applied: { status: "OK" } });
          default: return reply({});
        }
      },
    };
  }, fixture);
  const nav = async (i) => {
    if([4,5,6].includes(i)){
      await page.locator('nav [data-section="1"]').click();
      return page.locator('[data-control="'+i+'"]').click();
    }
    return page.locator('nav [data-section="'+i+'"]').click();
  };
  const button = (name) => page.getByRole("button", { name, exact: true });
  const toggle = (name, checked) => page.getByRole("switch", { name, checked, exact: true });
  await page.goto(new URL("./silune.html", import.meta.url).href);
  await button("Пропустить").click();
  await page.waitForFunction(() => window.testHost.prefs.onboarded);
  assert.equal(await page.evaluate(() => window.testHost.prefs.lang), "auto");
  assert.deepEqual(await page.evaluate(() => window.testHost.prefs.recentCommands), ["field-gate_button"]);

  await page.keyboard.press("Control+k");
  const search = page.getByRole("combobox", { name: "Поиск" });
  for (const removed of ["Наведение", "Отдача", "aim_speed"]) {
    await search.fill(removed);
    await page.getByText("Ничего не найдено", { exact: true }).waitFor();
  }
  await search.fill("о");
  await search.press("ArrowDown");
  assert.equal(await search.getAttribute("aria-activedescendant"), "search-hit-1");
  await search.press("ArrowUp");
  assert.equal(await search.getAttribute("aria-activedescendant"), "search-hit-0");
  await search.fill("Настройки");
  await search.press("Enter");
  await page.locator('nav [data-section="7"][aria-current="page"]').waitFor();
  await page.keyboard.press("Control+k");
  assert.equal(await page.locator("#search-hit-0").textContent(), "Настройки");
  await search.fill("Beta");
  await page.locator("#search-hit-0").filter({ hasText: "Beta" }).click();
  await page.locator("dialog[open] .diffList").waitFor();
  assert.equal(await page.evaluate(() => JSON.stringify(window.testHost.prefs).includes("Beta")), false);
  await page.keyboard.press("Escape");
  for (const key of ["gate_button", "trigger_ttl_ms", "zone_width"]) {
    await page.keyboard.press("Control+k");
    await search.fill(key);
    await search.press("Enter");
    await page.waitForFunction((id) => document.activeElement.id === id, key);
  }
  await nav(0);
  await nav(7);
  await toggle("Высокая контрастность", false).click();
  const transparency = page.getByRole("slider", { name: "Прозрачность", exact: true });
  assert.equal(await transparency.isDisabled(), true);
  await toggle("Высокая контрастность", true).click();
  await transparency.press("ArrowLeft");
  await page.waitForFunction(() => window.testHost.prefs.transparency === 95);
  await nav(0);
  await nav(7);
  assert.equal(await transparency.inputValue(), "95");
  const startup = "Запускать вместе с Windows";
  await toggle(startup, false).click();
  await toggle(startup, true).waitFor();
  await nav(0);
  await nav(7);
  await toggle(startup, true).waitFor();
  await page.evaluate(() => { window.testHost.state.sound = false; });
  await toggle("Звуки", false).waitFor();
  assert.equal(await toggle("Звуки интерфейса", false).isDisabled(), true);
  assert.equal(await button("Слушать").isDisabled(), true);
  await toggle("Звуки", false).click();
  await toggle("Звуки", true).waitFor();
  assert.equal(await page.evaluate(() => window.testHost.state.sound), true);
  await nav(0);
  await nav(7);
  await toggle("Звуки", true).waitFor();
  await toggle("Звуки интерфейса", false).click();
  await button("Слушать").click();
  assert.deepEqual(await page.evaluate(() => window.testHost.played[0]), {
    embedded: true, volume: 0.5,
  });
  await toggle("Звуки интерфейса", true).click();
  console.log("Language mode, persistent autostart, tray updates and sound enable OK");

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

  await page.evaluate(() => { window.testHost.failOnce = true; });
  await nav(5);
  await page.locator(".healthMetrics").getByText("Ответ в последнем сеансе").waitFor();
  assert.equal(await page.locator(".healthMetrics dd").last().innerText(), "—");
  await page.locator(".diagnosisFailure button").click();
  await page.locator(".diagnosisFailure").waitFor({ state: "detached" });
  await page.waitForFunction(() => document.querySelector(".healthMetrics div:last-child dd")?.innerText === "0");
  await page.evaluate(() => { window.testHost.pages = true; });
  await page.locator("#check-connection").click();
  await page.locator(".healthMetrics").getByText("99", { exact: true }).waitFor();
  await page.locator(".healthMetrics").getByText(/Всего файлов · 101 · Пропущено · 1/).waitFor();
  await page.locator(".tools").getByRole("button", { name: "Вперёд" }).click();
  await page.waitForFunction(() => window.testHost.offset === 100);
  await page.locator(".healthMetrics").getByText("1", { exact: true }).waitFor();
  await page.evaluate(() => { window.testHost.pages = false; });
  await button("Измерить").click();
  await nav(0);
  await nav(5);
  await page.locator(".performance").getByText(/P50/).waitFor({ timeout: 8000 });
  await page.locator(".performance").getByText(/Ввод → rAF · [1-9]/).waitFor();
  await page.locator(".performance").getByText("Открытие → rAF 1 / 2").waitFor();
  console.log("Independent diagnostic retry and measurement across pages OK");

  await page.keyboard.press("Control+k");
  await search.fill("Создать резервную копию");
  await search.press("Enter");
  await page.waitForFunction(() => window.testHost.created === 1);
  const modal = page.locator("dialog[open]");
  await page.locator(".revisionCompare button").click();
  await modal.getByRole("checkbox").waitFor();
  assert.deepEqual(await modal.locator(".diffList code").allTextContents(), ["5", "7", "6"]);
  await page.keyboard.press("Escape");
  await page.locator(".tools .row").filter({ hasText: "Beta" }).getByRole("button", { name: /Теги/ }).click();
  await modal.getByLabel("Папка").fill("Studio");
  await modal.locator("textarea").fill("Curated sample");
  await modal.getByRole("button", { name: "Сохранить", exact: true }).click();
  await page.locator("#library-folder").selectOption("Studio");
  assert.equal(await page.locator(".presetText").count(), 1);
  await page.locator(".tagQuery").fill("curated");
  assert.equal(await page.locator(".presetText").count(), 1);
  await page.locator(".presetCompare:not(.revisionCompare) button").click();
  await modal.locator(".diffHead").getByText("Alpha").waitFor();
  await modal.locator(".diffHead").getByText("Beta").waitFor();
  assert.deepEqual(await modal.locator(".diffList code").allTextContents(), ["1", "1", "2", "5", "5", "8"]);
  assert.equal(await modal.getByRole("checkbox").count(), 2);
  await modal.getByRole("checkbox").last().uncheck();
  await button("В черновик").click();
  assert.equal(await page.locator("#monitor").inputValue(), "2");
  assert.equal(await page.locator("#zone_width").inputValue(), "5");
  assert.equal(await page.evaluate(() => window.testHost.library[0].uses), 1);
  assert.equal(await page.evaluate(() => window.testHost.library[0].folder), "Studio");
  await button("Отменить").click();
  await nav(4);
  await page.locator(".rowlink").getByText("Beta", { exact: true }).click();
  await button("Снять выбор").click();
  assert.equal(await button("В черновик").isDisabled(), true);
  await button("Выбрать всё").click();
  assert.equal(await button("В черновик").isEnabled(), true);
  await page.keyboard.press("Escape");
  console.log("Profile comparison and selective application OK");
  await page.getByLabel("Название набора").fill("Alpha");
  await page.getByLabel("JSON набора").fill("{}");
  await button("Импортировать").click();
  await page.locator("dialog[open]").getByText("Поля вне редактора").click();
  await page.getByText("ui_theme", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await page.evaluate(() => window.testHost.imports.length), 0);
  await button("Импортировать").click();
  await modal.getByRole("checkbox").first().uncheck();
  await button("В черновик").click();
  assert.equal(await page.locator("#monitor").inputValue(), "1");
  assert.equal(await page.locator("#zone_width").inputValue(), "9");
  await button("Отменить").click();
  await nav(4);
  await page.getByLabel("Название набора").fill("Alpha");
  await page.getByLabel("JSON набора").fill("{}");
  await button("Импортировать").click();
  await modal.getByRole("checkbox").last().uncheck();
  await button("Сохранить набор").click();
  await modal.getByRole("alert").filter({ hasText: /Название уже занято/ }).waitFor();
  await page.waitForFunction(() => document.activeElement.getAttribute("aria-describedby") === "import-error");
  assert.equal(await modal.getByRole("checkbox").last().isChecked(), false);
  await modal.getByLabel("Название набора").fill("Test");
  await button("Сохранить набор").click();
  await page.waitForFunction(() => window.testHost.imports.length === 1);
  assert.equal(await page.evaluate(() => window.testHost.imports[0].name), "Test");
  console.log("Import preview, cancellation and explicit confirmation OK");

  await nav(1);
  const select = page.locator("#monitor");
  assert.equal(await select.inputValue(), "1");
  await page.locator("#zone_width").fill("6");
  await nav(0);
  await page.keyboard.press("Control+z");
  await page.locator("button.dirty").waitFor({ state: "detached" });
  await page.evaluate((values) => {
    window.testHost.state.values = { ...values, monitor: 2 };
  }, fixture.values);
  await page.waitForFunction(() => !!window.testHost.resume);
  await page.evaluate(() => window.testHost.resume());
  await nav(1);
  await page.waitForFunction(() => document.querySelector("#monitor").value === "2");
  await page.keyboard.press("Control+y");
  assert.equal(await page.locator("#zone_width").inputValue(), "6");
  assert.equal(await select.inputValue(), "2");
  await page.keyboard.press("Control+z");
  assert.equal(await select.inputValue(), "2");
  await page.keyboard.press("Control+y");
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => !!window.testHost.save);
  const replay = await page.evaluate(() => window.testHost.save);
  assert.equal(replay.original.monitor, 2);
  assert.deepEqual(replay.edits, { zone_width: 6 });
  await page.evaluate(() => { delete window.testHost.save; });
  console.log("Undo and redo across an external monitor change preserve both edits OK");

  await page.evaluate((values) => {
    window.testHost.state.values = { ...values, monitor: 1 };
  }, fixture.values);
  await page.waitForFunction(() => !!window.testHost.resume);
  await select.selectOption("3");
  await page.locator("button.dirty").waitFor();
  await page.evaluate(() => window.testHost.resume());
  await nav(0);
  await page.locator("button.dirty").click();
  await modal.locator(".diffList").waitFor();
  assert.deepEqual(await modal.locator(".diffList code").allTextContents(), ["2", "3"]);
  assert.equal(await modal.getByRole("checkbox").count(), 0);
  await page.keyboard.press("Escape");
  await nav(1);
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => !!window.testHost.save);
  const saved = await page.evaluate(() => window.testHost.save);
  assert.equal(saved.original.monitor, 2);
  assert.equal(saved.edits.monitor, 3);
  await page.evaluate(() => { window.testHost.delaySave = true; });
  const width = page.locator("#zone_width");
  await width.fill("7");
  await width.press("Control+s");
  await page.waitForFunction(() => !!window.testHost.finishSave);
  assert.equal(await page.locator("button.dirty").isDisabled(), true);
  await page.evaluate(() => window.testHost.finishSave());
  await page.locator("button.dirty").waitFor({ state: "detached" });
  await width.fill("9");
  assert.equal(await modal.count(), 0);
  assert.equal(await page.evaluate(() => document.activeElement.id), "zone_width");
  await page.locator("#zone_height").fill("12");
  await page.evaluate(() => { window.testHost.conflict = true; });
  await page.keyboard.press("Control+s");
  await modal.getByRole("checkbox").first().check();
  await modal.getByRole("button", { name: "Применить" }).click();
  await page.waitForFunction(() => window.testHost.save.resolutions.length === 2);
  assert.deepEqual(await page.evaluate(() => window.testHost.save.resolutions), [
    { key: "zone_width", disk: 10, use_draft: true },
    { key: "zone_height", disk: 11, use_draft: false },
  ]);
  console.log("Slow saves retain focus, grouped conflict choices preserve exact disk values OK");
  assert.deepEqual(errors, []);
  console.log("Save after delayed reload retains the displayed base OK");
  await page.close();
  await testModes(browser, fixture);
} finally {
  await browser.close();
}
