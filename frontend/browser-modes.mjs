import assert from "node:assert/strict";

// One private offline context per locale. As in WebView2, the host owns saved
// preferences across document lifetimes, independent of file: storage.
export async function testModes(browser, fixture) {
  const url = new URL("./silune.html", import.meta.url);
  for (const locale of ["en-US", "ru-RU", "pt-BR", "fr-FR", "de-DE", "es-ES", "tr-TR", "zh-CN", "ja-JP", "ko-KR"]) {
    const lang = locale.split("-")[0];
    const page = await browser.newPage({
      locale, offline: true, reducedMotion: "reduce",
      viewport: { width: 888, height: 575 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.setDefaultTimeout(5000);
    let saved = {};
    let startPage = 6;
    await page.exposeFunction("readHost", () => ({ prefs: saved, page: startPage }));
    await page.exposeFunction("writeHost", (prefs) => { saved = prefs; });
    await page.addInitScript((fixture) => {
      const state = {
        standalone: true, checked: false, connected: false, paused: true,
        lastProbe: null, trigger: false,
      };
      const monitors = [{ index: 1, name: "Дисплей 1", width: 1920, height: 1080 }];
      const host = window.testHost = { requests: [], prefs: {} };
      let receive;
      (window.chrome ??= {}).webview = {
        addEventListener(_, cb) { receive = cb; },
        postMessage({ seq, action, prefs }) {
          const send = (data) => queueMicrotask(() => receive({ data: { seq, data } }));
          host.requests.push(action);
          switch (action) {
            case "init": return window.readHost().then((snapshot) => {
              host.prefs = snapshot.prefs;
              state.page = snapshot.page;
              send({
                ...fixture, state, monitors, desktopOnly: true, profileName: "Studio",
                firstRun: !host.prefs.still, prefs: host.prefs, pictures: {},
              });
            });
            case "preferences":
              return window.writeHost(prefs).then(() => {
                host.prefs = prefs;
                send(prefs);
              });
            case "state": return send(state);
            case "recording": return send({
              revision: host.requests.length, folder: "Videos / Silune", source: null,
              cursor:false, stats:{elapsed_ms:0,levels:[]}, shortcuts:"off", tracks:[],sound:"off",
              video:{width:1920,height:1080,kbps:20000,fps:60,encoder:"hardware"},
            });
            case "monitors": case "devices": return send({ monitors, mice: [] });
            case "labLoad": return send([]);
            case "profiles": return send({ presets: [], revisions: [], limit: 9 });
            case "workspaceLoad": return send(null);
            case "sessions": return send({ sessions: [], offset: 0, skipped: 0, total: 0 });
            case "doctor": return send({
              source: "none", rows: [
                { label: "Последний сеанс", value: "записей пока нет" },
                { label: "Захват", value: "5×8 · 60 FPS · экран 2" },
                { label: "Образ в Silune", value: "не входит в версию для Windows" },
                { label: "Ответ платы на момент снимка", value: "0.025 с назад" },
              ],
              issues: [
                { code: "session.empty", action: "view_sessions", title: "Сохранённых сеансов пока нет", action_label: "Открыть сеансы" },
                { code: "profile.unreadable", action: "restore_profile", title: "Профиль недоступен" },
                { code: "device.no_reply", action: "reconnect", title: "Нет ответа платы" },
              ],
            });
            default: return send(null);
          }
        },
      };
    }, fixture);
    const nav = (n) => page.locator('nav [data-section="' + n + '"]');
    const open = async () => {
      await page.goto(url.href);
      await page.locator(".welcome[open]").waitFor();
    };
    await open();
    for (const exit of (["ru", "en"].includes(lang) ? ["escape", "cross", "skip", "finish"] : ["escape"])) {
      if (exit === "escape") await page.keyboard.press("Escape");
      if (exit === "cross") await page.locator(".welcome .dismiss").click();
      if (exit === "skip") await page.locator(".tourActions button").first().click();
      if (exit === "finish")
        for (let i = 0; i < 5; i++) await page.locator(".tourActions button.primary").click();
      await page.locator("dialog[open]").waitFor({ state: "detached" });
      await page.waitForFunction(() => window.testHost.prefs.lang === "auto");
      assert.equal(await page.evaluate(() => window.testHost.prefs.lang), "auto", locale + " " + exit);
      assert.equal(await page.evaluate(() => !!window.testHost.prefs.onboarded), ["skip", "finish"].includes(exit));
      assert.deepEqual(
        await page.locator("nav [data-section]").evaluateAll((buttons) =>
          buttons.map((b) => Number(b.dataset.section))),
        [0, 9, 10, 8, 7],
      );
      assert.equal(await page.locator(".management,.device,.controller-tabs,#trigger").count(),0);
      assert.equal(await page.locator(".audio-overview").count(),1);
      assert.deepEqual(await page.evaluate(()=>window.testHost.requests.filter(a=>["profiles","devices","probe","doctor","workspaceLoad","labLoad"].includes(a))),[]);
      await nav(8).click();
      await page.locator(".rec-lab").waitFor();
      assert.equal(await page.locator(".lab-tabs,.lab-pad").count(),0);
      await nav(9).click();
      await page.locator("main .recording .rec-console").waitFor();
      assert.equal(await nav(9).getAttribute("aria-current"), "page");
      assert.equal(await page.locator(".studio-open, .widget, .shell.mini").count(),0);
      assert.equal(await page.evaluate(() => window.testHost.requests.includes("openStudio")),false);
      assert.equal(page.context().pages().length,1);
      assert.equal(await page.locator(".recording").evaluate(el=>el.scrollWidth<=el.clientWidth+1),true,lang);
      await nav(7).click();
      await page.locator(".tools [role=switch]").first().click();
      await page.waitForFunction(() => window.testHost.prefs.still === true);
      await page.reload();
      await page.locator(".source-view").waitFor();
      assert.equal(await page.evaluate(() => window.testHost.prefs.still), true, locale + " restored preferences");
      assert.equal(await page.locator(".welcome").count(), 0, locale + " returning session");
      assert.equal(await page.locator("html").getAttribute("lang"), lang);
      assert.equal(await page.locator(".source-view > .frame-grid").getAttribute("aria-hidden"), "true");
      assert.equal(await page.locator(".silk").getAttribute("aria-hidden"), "true");
      assert.equal(await page.locator(".capture-dock,aside,.record-hero,.hub-cover").count(),0);
      assert.equal(await page.locator(".capture-controls .start-capture").isDisabled(),true);
      assert.equal(await page.locator(".activeProfile button").count(),0);
      assert.equal(await nav(1).count(),0);
      if (lang === "ru" && exit === "finish") {
        for (const id of [2, 3]) {
          startPage = id;
          await page.reload();
          await page.locator(".source-view").waitFor();
          assert.equal(await nav(0).getAttribute("aria-current"), "page");
        }
      }
      if (exit !== "finish" && ["ru", "en"].includes(lang)) {
        saved = {};
        startPage = 6;
        await open();
      }
    }
    const settings=nav(7);
    if(lang==="ru"){
      await settings.click({clickCount:9,delay:25});
      assert.equal(await page.locator("#developer-controls").count(),0);
      await nav(0).click();
      await settings.click();
      assert.equal(await page.locator("#developer-controls").count(),0);
      await nav(0).click();
      await page.keyboard.press("Control+k");
      await page.locator(".command-bar input").fill("Триггер");
      assert.equal(await page.locator(".hits [role=option]").count(),0);
      await page.keyboard.press("Escape");
    }
    await settings.click({clickCount:10,delay:28});
    await page.locator("#developer-controls").waitFor();
    assert.equal(await nav(1).count(),0);
    assert.equal(await page.locator("#show-trigger").getAttribute("aria-checked"),"false");
    await page.locator("#show-trigger").click();
    await nav(1).waitFor();
    assert.equal(saved.showTrigger,true);
    assert.equal(saved.startTrigger,false);
    await nav(1).click();
    await page.locator(".editor #start-trigger").waitFor();
    assert.equal(await page.locator("#start-trigger").getAttribute("aria-checked"),"false");
    assert.equal(await page.locator(".activeProfile button").textContent(),"Studio");
    assert.equal(await page.evaluate(()=>window.testHost.requests.some(k=>["probe","trigger","reconnect"].includes(k))),false);
    await page.locator(".device .status button").click();
    await page.locator(".diagnosis .row").nth(3).waitFor();
    await page.locator(".diagnosis summary").click();
    if (lang !== "ru") assert.doesNotMatch(await page.locator(".diagnosis").innerText(), /[а-яё]/i);
    assert.equal(await page.evaluate(() => window.testHost.requests.includes("firmwareInfo")), false);
    if(lang==="ru"){
      await page.reload();
      await nav(1).waitFor();
      await settings.click();
      assert.equal(await page.locator("#developer-controls").count(),0);
      await nav(0).click();
      await settings.click({clickCount:10,delay:26});
      await page.locator("#show-trigger").click();
      await nav(1).waitFor({state:"detached"});
      assert.equal(saved.startTrigger,false);
      startPage=1;await page.reload();
      await page.locator(".source-view").waitFor();
      assert.equal(await nav(1).count(),0);
      assert.equal(page.context().pages().length,1);
    }
    if (lang === "en") {
      saved = { lang: "ru", still: true };
      await page.reload();
      await page.locator(".source-view").waitFor();
      assert.equal(await page.locator("html").getAttribute("lang"), "ru");
    }
    assert.deepEqual(errors, []);
    await page.close();
  }
  console.log("Desktop-only navigation, welcome dismissals, upgrades and diagnostics in ten locales OK");
}
