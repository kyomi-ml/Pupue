// Optional headless QA. The static export has no Playwright dependency.
import { createRequire } from "node:module";
import { mkdir, stat } from "node:fs/promises";
import assert from "node:assert/strict";
import { languages, pages, route } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
  args: ["--mute-audio", "--disable-background-networking", "--enable-unsafe-swiftshader"],
  headless: true,
});
const output = new URL("dist/", import.meta.url);
const errors = [];
const go = (page, lang, id) => page.goto(new URL(route(lang, id), output).href, { waitUntil: "domcontentloaded" });
try {
  for (const width of [390, 1440]) {
    const cold = await browser.newPage({ offline: true, viewport: { width, height: 900 } });
    const requests = [];
    cold.on("request", (req) => requests.push(req.url()));
    await go(cold, "ru", "home");
    await cold.waitForLoadState("load");
    await cold.evaluate(async () => {
      const images = Array.from(document.images).filter((img) => img.loading !== "lazy");
      await Promise.all([document.fonts.ready, document.querySelector(".hero .recorder img").decode(),
        ...images.map((img) => img.decode())]);
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    let bytes = 0;
    for (const url of requests) {
      assert.ok(url.startsWith(output.href), url);
      assert.doesNotMatch(url, /\.mp4$|zowie|\.png$/);
      bytes += (await stat(new URL(url))).size;
    }
    assert.ok(bytes < 1000000, "Home loads " + bytes + " bytes before interaction");
    console.log("RU " + width + " px · " + bytes + " local bytes including HTML");
    await cold.close();
  }
  const page = await browser.newPage({ offline: true, viewport: { width: 1440, height: 900 } });
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {if (m.type() === "error") errors.push(m.text());});
  page.on("request", (r) => {if (/^https?:/.test(r.url())) errors.push("external request " + r.url());});
  page.setDefaultTimeout(12000);
  page.setDefaultNavigationTimeout(30000);
  await go(page, "en", "lab");
  await page.locator(".silhouette").evaluate((el) => el.decode());
  assert.match(await page.locator(".silhouette").evaluate((el) => el.currentSrc), /ulx-960\.webp$/);
  assert.equal(await page.locator(".silhouette.monitor").count(), 0);
  const zoom = page.getByLabel("Zoom", {exact: true});
  await zoom.press("End");
  assert.equal(await zoom.inputValue(), "125");
  await page.getByRole("button", { name: "Reset demo" }).click();
  assert.equal(await zoom.inputValue(), "100");
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.querySelector(".app-frame").getAnimations().map((a) => a.finished));
  });
  await page.locator(".stage").evaluate(el => el.scrollIntoView({block:"center", behavior:"instant"}));
  const stage = await page.locator(".stage").boundingBox();
  assert.equal(await page.evaluate(({x,y})=>!!document.elementFromPoint(x+35,y+120)?.closest(".stage"),stage),true);
  await page.mouse.move(stage.x + 35, stage.y + 120);
  await page.mouse.down();
  await page.mouse.move(stage.x + 135, stage.y + 120, {steps: 5});
  await page.mouse.up();
  await page.waitForFunction(()=>document.querySelector('.app-frame input[aria-label="Zoom"]')?.value==="115");
  assert.equal(await zoom.inputValue(), "115");
  const scale = await page.locator(".silhouette[aria-hidden=false]").evaluate((image) =>
    new DOMMatrix(getComputedStyle(image).transform).a);
  assert.equal(scale, 1.15);
  const display = page.getByRole("radio", {name: "Display"});
  const mouse = page.getByRole("radio", {name: "Mouse"});
  await mouse.scrollIntoViewIfNeeded();
  const from = await mouse.boundingBox();
  const to = await display.boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, {steps: 6});
  await page.mouse.up();
  await page.locator(".app-frame").getByText("ZOWIE XL2586X", {exact: true}).waitFor();
  await page.locator(".evidence").getByRole("link", {name:/ZOWIE XL2586X Illustration/}).waitFor();
  await mouse.click();
  await display.click();
  await page.getByRole("img", {name: "ZOWIE XL2586X"}).waitFor();
  await page.locator(".silhouette.monitor").evaluate((el) => el.decode());
  assert.match(await page.locator(".silhouette.monitor").evaluate((el) => el.currentSrc), /zowie-960\.webp$/);
  await display.press("ArrowRight");
  await page.getByRole("switch", {name: "Silver wave"}).click();
  assert.equal(await page.locator(".strands").count(), 0);
  await go(page, "en", "home");
  assert.equal(await page.locator("video").count(), 0);
  await page.getByRole("link", {name: "Quick start"}).click();
  await page.waitForURL(/docs\/index.html$/);
  await go(page, "ru", "changelog");
  await page.getByRole("button", {name: "Смотреть демо · 1.0.0"}).click();
  await page.waitForFunction(() => document.querySelector("video")?.currentTime > .1);
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.querySelector("video").paused);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("data-open")), "film");
  await go(page, "en", "lab");
  await page.getByRole("button", {name: "Start test"}).click();
  const pad = page.locator("#pad");
  await pad.scrollIntoViewIfNeeded();
  const rect = await pad.boundingBox();
  const counts = page.locator(".numbers dd");
  await page.mouse.move(rect.x + 44, rect.y + 40);
  await page.mouse.move(rect.x + 186, rect.y + 115, { steps: 18 });
  await page.mouse.click(rect.x + 185, rect.y + 120);
  await page.mouse.click(rect.x + 185, rect.y + 120, {button: "right"});
  await page.mouse.click(rect.x + 185, rect.y + 120, {button: "middle"});
  await page.mouse.wheel(0, 100);
  await page.waitForFunction(() => Array.from(document.querySelectorAll(".numbers dd")).every((dd) => Number(dd.textContent) > 0));
  assert.equal((await counts.allTextContents())[1], "3");
  await page.getByRole("button", {name: "Pause test"}).click();
  const before = await counts.allTextContents();
  await pad.click();
  assert.deepEqual(await counts.allTextContents(), before);
  await page.getByRole("button", {name: "Clear data"}).click();
  assert.deepEqual(await counts.allTextContents(), ["0","0","0"]);
  console.log("Desktop interactions, keyboard, video, pointer test, pause and clear OK");

  await go(page, "en", "lab");
  await page.getByRole("radio", {name: "Profile"}).click();
  const wave = page.getByRole("switch", {name: "Silver wave"});
  await wave.click();
  await page.getByRole("link", {name: "See editor features"}).press("Enter");
  assert.equal(new URL(page.url()).hash, "#editor");
  await page.locator("#editor:focus").waitFor();
  assert.equal(await wave.getAttribute("aria-checked"), "false");
  await go(page, "en", "features");
  assert.equal(await page.locator("video").count(), 0);
  await page.getByRole("link", {name: "Quick start"}).click();
  await page.waitForURL(/docs\/index.html$/);
  await go(page, "en", "changelog");
  await page.getByRole("button", {name: "Watch demo · 1.0.0"}).click();
  await page.waitForFunction(() => document.querySelector("#film video")?.currentTime > .2);
  const film = page.locator("#film video");
  assert.ok(await film.evaluate((v) => !v.muted && Math.abs(v.duration - 14.6) < .05 &&
    v.videoWidth === 1920 && v.videoHeight === 1080 &&
    (v.webkitAudioDecodedByteCount === undefined || v.webkitAudioDecodedByteCount > 0)));
  await film.evaluate((v) => { v.currentTime = 13.3; });
  await page.waitForFunction(() => {
    const v = document.querySelector("#film video");
    return !v.seeking && v.currentTime > 13.3 && v.readyState >= 2;
  });
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.querySelector("#film video").paused);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("data-open")), "film");
  console.log("Quick start links and archived 1.0.0 video playback, pause and focus return OK");

  // A real touch sequence keeps implicit pointer capture outside the pad.
  const touchPage = await browser.newPage({
    offline: true, hasTouch: true, viewport: {width: 390, height: 844},
  });
  touchPage.setDefaultTimeout(8000);
  touchPage.on("pageerror", (e) => errors.push(e.message));
  // Keep the OS clipboard untouched, including on the permission-denied path.
  await touchPage.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: { async writeText(value) {
        if (window.denyCopy) throw Error("Permission denied");
        window.copied = value;
      } },
    });
  });
  await go(touchPage, "ru", "lab");
  await touchPage.locator(".silhouette").evaluate((el) => el.decode());
  assert.match(await touchPage.locator(".silhouette").evaluate((el) => el.currentSrc), /ulx-480\.webp$/);
  await go(touchPage, "ru", "home");
  await touchPage.locator(".mobile-copy button").click();
  assert.ok((await touchPage.evaluate(() => window.copied)).endsWith("/" + release.files.msi.name));
  await touchPage.getByRole("link", { name: "Быстрый старт" }).click();
  await touchPage.waitForURL(/ru\/docs\/index.html$/);
  await go(touchPage, "ru", "download");
  const card = touchPage.locator(".installer");
  assert.equal(await card.getByRole("link").count(), 1);
  assert.ok(await card.getByText(release.files.msi.sha256, { exact: true }).isVisible());
  await card.getByRole("button", { name: "Скопировать ссылку" }).click();
  assert.equal(await touchPage.evaluate(() => window.copied), await card.getByRole("link").getAttribute("href"));
  const copy = card.getByRole("button", { name: "Скопировать SHA-256" });
  await copy.click();
  assert.equal(await touchPage.evaluate(() => window.copied), release.files.msi.sha256);
  await touchPage.evaluate(() => { window.denyCopy = true; });
  await copy.click();
  assert.equal(await card.getByLabel("Скопируйте вручную").inputValue(), release.files.msi.sha256);
  console.log("Responsive WebP, mobile CTA, copy and denied clipboard fallback OK");
  await go(touchPage, "ru", "lab");
  await touchPage.getByRole("button", {name: "Начать тест"}).click();
  await touchPage.locator(".pad.active").evaluate((el) => el.scrollIntoView({block: "center"}));
  const grid = await touchPage.locator("#pad").boundingBox();
  const input = await touchPage.context().newCDPSession(touchPage);
  const touch = (type, x, y) => input.send("Input.dispatchTouchEvent", {
    type, touchPoints: type === "touchEnd" ? [] : [{x: grid.x + x, y: grid.y + y, id: 1}],
  });
  await touch("touchStart", 40, 55);
  await touch("touchMove", 90, 100);
  await touchPage.waitForFunction(() => document.querySelector(".numbers dd").textContent === "1");
  await touch("touchMove", 100, -30);
  await touch("touchMove", 150, -20);
  await touch("touchMove", 220, 100);
  await touch("touchEnd");
  await touchPage.waitForFunction(() => Number(document.querySelector(".numbers dd").textContent) >= 2);
  assert.deepEqual(await touchPage.locator(".numbers dd").allTextContents(), ["2", "1", "0"]);
  const gap = await touchPage.locator("#pad canvas").evaluate((el) =>
    el.getContext("2d").getImageData(150, 94, 10, 12).data.every((value) => value === 0));
  assert.ok(gap, "Re-entering the grid must start a new segment");
  await touchPage.close();
  console.log("Touch capture ignores outside moves and restarts the trace on re-entry OK");

  await go(page, "en", "devices");
  await page.getByRole("searchbox").fill("ulx");
  await page.waitForFunction(() => document.querySelectorAll(".device-list li").length === 1);
  await page.locator(".directory select").selectOption("checked");
  await page.getByRole("button", {name: "Clear filters"}).click();
  assert.equal(await page.locator(".device-list li").count(), 5);
  await page.getByText("Finalmouse ULX", {exact:true}).click();
  await page.locator(".lang").click();
  assert.ok(page.url().endsWith("/ru/devices/ulx/index.html"));
  await page.setViewportSize({width: 390, height: 844});
  await page.getByRole("button", {name: "Открыть меню"}).click();
  await page.locator("#menu").getByRole("link", {name: "Сообщество", exact:true}).click();
  await page.locator("form").waitFor();
  for (const [field, text] of Object.entries({
    model: "test@example", connection: "USB", version: "6.0.0", windows: "Windows 11", steps: "One click", observed: "One event",
  })) await page.locator('[name="' + field + '"]').fill(text);
  await page.locator("form button").click();
  await page.getByRole("alert").waitFor();
  await page.locator('[name="model"]').fill("Demo mouse");
  await page.locator("form button").click();
  assert.ok((await page.locator(".draft textarea").inputValue()).includes("Demo mouse"));
  await page.locator('[name="version"]').fill("changed");
  assert.equal(await page.locator(".draft").count(), 0);
  const staticPage = await browser.newPage({ offline: true, javaScriptEnabled: false });
  await go(staticPage, "en", "community");
  assert.equal(await staticPage.locator("form :enabled").count(), 0);
  await staticPage.close();
  console.log("Device filtering, locale switch, mobile navigation, draft and redaction hint OK");

  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const lang of languages) for (const id of Object.keys(pages)) {
    await go(page, lang, id);
    await page.evaluate(() => document.fonts.ready);
    for (const width of [320, 390, 768, 1024, 1440]) {
      await page.setViewportSize({width, height: 900});
      const result = await page.evaluate(() => {
        const failed = [];
        if (document.documentElement.scrollWidth > innerWidth + 1) failed.push("body");
        for (const el of document.querySelectorAll("h1,h2,.scope,.inspector,button,a,input,select,textarea")) {
          const box = el.getBoundingClientRect();
          if (box.width > 0 && (box.right > innerWidth + 1 || box.left < -1)) failed.push(el.className || el.nodeName);
        }
        return failed;
      });
      if (result.length) errors.push([lang,id,width,result]);
    }
  }
  assert.deepEqual(errors, []);
  console.log("34 pages at 5 widths, offline requests and console errors OK");
  if (process.env.SILUNE_SHOTS) {
    await mkdir(process.env.SILUNE_SHOTS, {recursive:true});
    for (const id of ["home", "lab", "devices", "community", "download", "benchmarks"]) {
      await go(page, "en", id);
      await page.screenshot({path: process.env.SILUNE_SHOTS + "/" + id + ".png"});
    }
  }
} finally {
  await browser.close();
}
