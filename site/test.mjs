import { test } from "node:test";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { readFile, stat } from "node:fs/promises";
import { categories, devices, filterDevices, languages, pages, route, types, verificationSource } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };
import { checkRecord, releaseFromGitHub } from "./release.mjs";
import { artwork, widths, file } from "./illustrations.mjs";

const output = new URL("dist/", import.meta.url);
const downloadTag = release.archiveTag ?? "v" + release.version;
const stable = release.channel === "stable" && !release.archiveTag;
const update102 = stable && !["1.0.0", "1.0.1"].includes(release.version);
const update103 = update102 && release.version !== "1.0.2";
const update104 = update103 && release.version !== "1.0.3";
const update105 = update104 && release.version !== "1.0.4";
const guideName = update105 ? "STUDIO-1.0.5.md" : update104 ? "STUDIO-1.0.4.md" : update103 ? "STUDIO-1.0.3.md" : update102 ? "STUDIO-1.0.2.md" : "STUDIO.md";

test("search handles alternate spacing, Russian device types and evidence filters", () => {
  assert.deepEqual(filterDevices("rival3").map((d) => d.slug), ["rival-3"]);
  assert.deepEqual(filterDevices("ULX", "checked"), []);
  assert.deepEqual(filterDevices("Монитор").map((d) => d.slug), ["xl2586x"]);
  assert.equal(filterDevices("USB Host Shield 2.0")[0].status, "reference");
  assert.equal(filterDevices("несуществующая модель").length, 0);
});

test("records have stable unique routes, evidence sources and a scope in both languages", () => {
  assert.equal(new Set(devices.map((d) => d.slug)).size, devices.length);
  for (const d of devices) {
    assert.match(d.slug, /^[a-z0-9-]+$/);
    assert.ok(Object.hasOwn(types, d.type) && Object.hasOwn(categories, d.status));
    for (const values of [d.summary, d.scope, d.source]) {
      assert.equal(values.length, 2);
      assert.ok(values.every((entry) => entry.trim()));
    }
    for (const href of d.source) assert.match(href, /^https:\/\/github\.com\/kyomi-ml\/Silune\//i);
  }
  assert.throws(() => route("ru", "no-such-page"));
});

test("all built pages have localized markup, local resources and working internal links", async () => {
  const localFiles = new Set();
  for (const lang of languages) {
    for (const id of Object.keys(pages)) {
      const file = new URL(route(lang, id), output);
      const html = await readFile(file, "utf8");
      const canonical = "https://kyomi-ml.github.io/Silune/" + route(lang, id).replace(/index\.html$/, "");
      assert.ok(html.includes('rel="canonical" href="' + canonical + '"'));
      assert.ok(html.includes('property="og:image" content="https://kyomi-ml.github.io/Silune/assets/social-preview.jpg"'));
      assert.ok(html.includes('<html lang="' + lang + '"'), file.href);
      assert.equal((html.match(/<h1(?:\s|>)/g) || []).length, 1, file.href);
      assert.ok(html.includes('hrefLang="en"') && html.includes('hrefLang="ru"'), file.href);
      assert.ok(!html.includes("localhost") && !html.includes("file:///"), file.href);
      const current = "https://github.com/kyomi-ml/Silune/releases/download/" + downloadTag + "/";
      for (const [, value] of html.matchAll(/ (?:href|src|data-copy)="([^"]+)"/g)) {
        if (value.startsWith(current)) assert.equal(value, current + release.files.msi.name, file.href);
        if (!stable) assert.doesNotMatch(value, /\/(?:releases\/(?:tag|download)|blob|tree|raw)\/v1\.0\.0\b/, file.href);
      }
      for (const [, kind, value] of html.matchAll(/ (href|src|content)="([^"]+)"/g)) {
        if (kind === "content") continue;
        if (value.startsWith("#")) {
          assert.ok(html.includes('id="' + value.slice(1) + '"'), value);
          continue;
        }
        const target = new URL(value.replaceAll("&amp;", "&"), file);
        if (target.protocol === "https:") {
          assert.equal(kind, "href", value);
          if (target.hostname === "kyomi-ml.github.io") {
            assert.equal(target.href, "https://kyomi-ml.github.io/Silune/" + route(lang,id).replace(/index\.html$/, ""));
            continue;
          }
          assert.ok(["github.com", "docs.github.com"].includes(target.hostname));
          assert.doesNotMatch(target.pathname, /^\/kyomi-ml\/Pupue(?:\/|$)/i);
          assert.doesNotMatch(target.pathname, /\/(?:releases\/latest|(?:blob|tree|raw|releases\/(?:tag|download))\/v[4-7]\.)/);
          continue;
        }
        assert.ok(target.href.startsWith(output.href), value);
        localFiles.add(target.href);
      }
    }
  }
  for (const url of localFiles) assert.ok((await stat(new URL(url))).isFile(), url);
  const css = await readFile(new URL("assets/style.css", output), "utf8");
  for (const [, font] of css.matchAll(/url\("([^"]+)"\)/g)) {
    assert.ok((await stat(new URL("assets/" + font, output))).isFile());
  }
});

test("the guide covers local recording and leaves archived commands in release history", async () => {
  for (const lang of languages) {
    const guide = await readFile(new URL(route(lang, "docs"), output), "utf8");
    const history = await readFile(new URL(route(lang, "changelog"), output), "utf8");
    for (const cmd of [".\\Silune.exe --silune", ".\\pupue.exe --silune", "/blob/master/docs/SILUNE-6.md"]) {
      assert.ok(history.includes(cmd));
      assert.ok(!guide.includes(cmd));
    }
    assert.ok(guide.includes("%LOCALAPPDATA%\\Pupue"));
    const footer = guide.match(/<footer\b[^>]*>([\s\S]+?)<\/footer>/)?.[1];
    assert.match(footer, /Silune (on|на) GitHub/);
    assert.ok(footer.includes('href="https://github.com/kyomi-ml/Silune"'));
  }
});

test("verification commands pin the original workflow for archive, tag and manual builds", async () => {
  assert.equal(verificationSource("1.0.2"), "--source-ref refs/heads/master --source-digest d379b8a15d8eaf398a58935549388e72c052f197");
  assert.equal(verificationSource("1.0.3"), "--source-ref refs/tags/v1.0.3");
  assert.equal(verificationSource("1.0.4"), "--source-ref refs/tags/v1.0.4");
  assert.equal(verificationSource("7.1.0"), "--source-ref refs/tags/v7.1.0");
  for (const lang of languages) {
    const security = await readFile(new URL(route(lang, "security"), output), "utf8");
    assert.ok(security.includes("gh attestation verify .\\pupue.exe --owner kyomi-ml --signer-workflow kyomi-ml/Pupue/.github/workflows/release.yml --source-digest 62851746815e8c15e58ad79496b2c399a93e0837"));
    assert.ok(security.includes("gh attestation verify .\\" + release.files.msi.name + " --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml " + verificationSource(release.version)));
    assert.ok(security.includes("https://github.com/kyomi-ml/Silune/security/advisories/new"));
  }
});

test("the recording overview and short film match the checked-in assets and older tours stay in the archive", async () => {
  for (const lang of languages) {
    const home = await readFile(new URL(route(lang,"home"),output),"utf8");
    const lab = await readFile(new URL(route(lang,"lab"),output),"utf8");
    for (const d of devices) assert.ok(lab.includes(d.name) && lab.includes(localLabel(d,lang)));
    assert.doesNotMatch(home,/colour trigger|триггер|data-widget="Showcase"|ulx-480/i);
    for(const image of ["studio","recording-active","clips"]) assert.ok(home.includes(image+"-"+lang+".webp"));
  }
  function localLabel(d,lang){return categories[d.status][lang==="ru"?1:0]}
  for (const asset of ["social-preview.jpg", "silune-short.mp4"]) {
    assert.ok((await readFile(new URL("assets/"+asset,output))).equals(await readFile(new URL("../media/"+asset,import.meta.url))));
  }
  const movie = await readFile(new URL("assets/silune-short.mp4", output));
  assert.equal(createHash("sha256").update(movie).digest("hex"),
    "716b705efc8df678dccab3ca5fc61f216e8972f090b32388c801fa8c81088426", "Original 1.0.0 film");
  assert.ok(movie.indexOf("moov") > 0 && movie.indexOf("moov") < movie.indexOf("mdat"), "MP4 fast start");
  for (const tag of ["avc1", "mp4a", "Silune 1.0.0", "Scenes / Clip editor / Recording / Audio mixer / Overview"]) {
    assert.ok(movie.includes(tag), "Missing video tag " + tag);
  }
  const cover = await readFile(new URL("assets/overview.png", output));
  assert.ok(cover.equals(await readFile(new URL("../media/studio-en.png", import.meta.url))));
  for (const lang of languages) {
    for (const page of ["home", "features"]) {
      const html = await readFile(new URL(route(lang, page), output), "utf8");
      assert.doesNotMatch(html, /<video |data-open="film"|silune-(?:[56]|short)\.mp4|candidate|кандидат/i);
      assert.ok(html.includes(lang === "ru" ? "Быстрый старт" : "Quick start"));
    }
    const history = await readFile(new URL(route(lang, "changelog"), output), "utf8");
    assert.equal(history.match(/<video /g)?.length ?? 0, stable ? 1 : 0);
    if (stable) {
      assert.match(history, /<video [^>]*src="[^"]*silune-short\.mp4"/);
      assert.ok(history.includes("Silune 1.0.0 ·"));
      assert.match(history, /<video [^>]*preload="none"[^>]*width="1920" height="1080"/);
      assert.match(history, /data-open="film"[^>]*>[\s\S]*?1\.0\.0/);
    }
    assert.ok(history.includes("/releases/download/v0.5.0/silune.mp4"));
  }
});

// The static site build requires only Node. Media builds also set FFMPEG to
// compare the decoded archive with its own tagged UI and check audio without playback.
if (process.env.FFMPEG) test("the archived film has five moving shots of 1.0.0 and sound in each", () => {
  const film = new URL("assets/silune-short.mp4", output);
  const decode = (file, args) => execFileSync(process.env.FFMPEG, [
    "-nostdin", "-loglevel", "error", "-xerror", "-threads", "2", "-i",
    Buffer.isBuffer(file) ? "pipe:0" : fileURLToPath(file), ...args, "pipe:1",
  ], { input: Buffer.isBuffer(file) ? file : undefined, windowsHide: true, maxBuffer: 8 * 1024 * 1024 });
  const image = (file, crop = "") => decode(file, [
    "-map", "0:v:0", "-vf", crop + "scale=111:72:flags=area,format=gray", "-fps_mode", "passthrough", "-f", "rawvideo",
  ]);
  // Each camera move settles on a centered 1332 x 864 shot before the cut.
  const frames = image(film, "crop=1332:864:294:108,");
  const audio = decode(film, ["-map","0:a:0","-ar","8000","-ac","1","-f","s16le"]);
  const size = 111 * 72;
  assert.equal(frames.length, 876 * size);
  assert.ok(Math.abs(audio.length / 16000 - 14.6) < 0.05, "Audio duration");
  const frame = i => frames.subarray(i * size, (i + 1) * size);
  const diff = (a,b) => a.reduce((sum,v,i) => sum + Math.abs(v-b[i]),0) / size;
  let start = 0;
  for (const [name,end] of [["studio-scenes-ru",168],["studio-editor-ru",336],["recording-active-ru",516],
      ["recording-mixer-ru",696],["studio-en",876]]) {
    const source = image(execFileSync("git", ["show", "v1.0.0:media/" + name + ".png"], {
      cwd: fileURLToPath(new URL("../", import.meta.url)), windowsHide: true, maxBuffer: 8 * 1024 * 1024,
    }));
    const still = frame(end - 9);
    const error = diff(still,source);
    assert.ok(error < 3, name + " frame differs from tagged 1.0.0 UI by " + error);
    assert.ok(diff(frame(start + 10),still) > 3, name + " has no camera movement");
    const samples = audio.subarray(Math.floor(start * 8000/60)*2, Math.floor(end * 8000/60)*2);
    let sum = 0;
    for (let i=0; i<samples.length; i+=2) sum += Math.abs(samples.readInt16LE(i));
    assert.ok(sum > samples.length * 4, name + " is silent");
    start = end;
  }
});

test("the sole MSI, its copyable digest and verification instructions agree across locales", async () => {
  const { version, files } = release;
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.equal(typeof release.authenticode, "boolean");
  assert.deepEqual(Object.keys(files), ["msi"]);
  const { name, size, sha256 } = files.msi;
  assert.equal(name, "Silune-" + version + "-windows-x64.msi");
  assert.ok(Number.isSafeInteger(size) && size > 0);
  assert.match(sha256, /^[a-f0-9]{64}$/);
  const url = "https://github.com/kyomi-ml/Silune/releases/download/" + downloadTag + "/" + name;
  for (const lang of languages) {
    const html = await readFile(new URL(route(lang, "download"), output), "utf8");
    assert.ok(html.includes('href="https://github.com/kyomi-ml/Silune/releases/tag/' + downloadTag + '"'));
    assert.ok(html.includes("Silune " + downloadTag.slice(1)));
    assert.equal(html.includes("Pre-release"), Boolean(release.archiveTag) || release.channel === "preview");
    if (!release.archiveTag) {
      assert.ok(html.includes(release.windowsVersion));
      assert.ok(html.includes("/blob/master/docs/" + guideName + "#" + lang));
    }
    assert.ok(html.includes('dateTime="' + release.publishedAt + '"'));
    assert.equal(html.split('href="' + url + '"').length - 1, 1);
    assert.ok(html.includes('data-copy="' + url + '"'));
    assert.ok(html.includes('data-copy="' + sha256 + '"'));
    assert.ok(html.includes("<code>" + sha256 + "</code>"));
    assert.match(html, /Authenticode/);
    assert.doesNotMatch(html, /candidate|кандидат|\.sha256|\.zip|\.exe/i);
    const security = await readFile(new URL(route(lang, "security"), output), "utf8");
    assert.ok(security.includes("Get-FileHash .\\" + name));
    assert.ok(security.includes(sha256));
    assert.ok(security.includes("/blob/master/docs/releases/v" + version + "/pupue.release.json"));
    assert.doesNotMatch(security, /\.sha256/i);
  }
});

test("the archive keeps its signed MSI and release history stops at the public version", async () => {
  if (release.archiveTag) {
    assert.equal(release.archiveTag, "v0.7.3");
    assert.equal(release.version, "7.1.0");
    const manifest = JSON.parse(await readFile(new URL("../docs/releases/v7.1.0/pupue.release.json", import.meta.url), "utf8"));
    assert.equal(manifest.files[release.files.msi.name], release.files.msi.sha256);
  }
  for (const lang of languages) {
    const roadmap = await readFile(new URL(route(lang, "roadmap"), output), "utf8");
    assert.ok(roadmap.includes("Silune " + downloadTag.slice(1)));
    assert.match(roadmap, /Rust/);
    assert.ok(roadmap.includes("NVIDIA") && roadmap.includes("AMD"));
    assert.ok(roadmap.includes(lang === "ru" ? "Синхронизация звука" : "Audio sync"));
    const history = await readFile(new URL(route(lang, "changelog"), output), "utf8");
    assert.equal(history.includes("Silune 1.0.0 · "), stable);
    const update101 = stable && release.version !== "1.0.0";
    assert.equal(history.includes("Silune 1.0.1 · "), update101);
    assert.equal(history.includes("Silune 1.0.2 · "), update102);
    assert.equal(history.includes("Silune 1.0.3 · "), update103);
    assert.equal(history.includes("Silune 1.0.5 · "), update105);
    assert.equal(history.includes("Silune 1.0.4 · "), update104);
    if (update104) {
      assert.ok(history.indexOf("Silune 1.0.4 · ") < history.indexOf("Silune 1.0.3 · "));
      assert.ok(history.includes(lang === "ru" ? "тёмной темы" : "dark mode"));
      assert.ok(history.includes(lang === "ru" ? "высокая контрастность" : "high contrast"));
      assert.ok(history.includes(lang === "ru" ? "системные цвета" : "system colors"));
    }
    if (update103) {
      assert.ok(history.indexOf("Silune 1.0.3 · ") < history.indexOf("Silune 1.0.2 · "));
      assert.ok(history.includes(lang === "ru" ? "Убрать из библиотеки" : "Remove from library"));
    }
    if (stable) {
      const guide = await readFile(new URL(route(lang, "docs"), output), "utf8");
      if (update105) {
        assert.ok(history.indexOf("Silune 1.0.5 · ") < history.indexOf("Silune 1.0.4 · "));
        assert.ok(guide.includes(lang === "ru" ? "Буфер в ОЗУ" : "Replay in RAM"));
        assert.ok(guide.includes("02:00"));
        assert.doesNotMatch(guide, /SSD|Хранить последние кадры|Keep recent footage/);
      }
      assert.ok(history.includes("0x80070005"), lang + " camera session error");
      assert.ok(history.includes("RTMPS") && history.includes(lang === "ru" ? "только на локальных серверах" : "local servers only"));
      assert.equal(guide.includes("/docs/STUDIO-1.0.1.md"), update101 && !update102);
      assert.equal(guide.includes("/docs/STUDIO-1.0.2.md"), update102 && !update103);
      assert.equal(guide.includes("/docs/STUDIO-1.0.3.md"), update103 && !update104);
      assert.equal(guide.includes("/docs/STUDIO-1.0.4.md"), update104 && !update105);
      assert.equal(guide.includes("/docs/STUDIO-1.0.5.md"), update105);
      assert.equal(guide.includes(lang === "ru" ? "Меню в трее Windows" : "Use the Windows tray menu"), update104);
      if (update104) assert.ok(guide.includes("Enter") && guide.includes("Esc"));
      if (update101) assert.ok(guide.includes("DXGI"));
      assert.match(history, lang === "ru" ? /экспериментальная/i : /experimental/i);
      assert.match(history, lang === "ru" ? /не подтверждена/i : /unverified/i);
    }
    if (!release.archiveTag) {
      const current = release.version.split(".").map(Number);
      for (let patch=0;patch<=6;patch++) {
        const published=current[0]!==0||current[1]>8||current[1]===8&&current[2]>=patch;
        assert.equal(history.includes("Silune 0.8."+patch+" · "),published,lang+" history "+patch);
      }
    }
    for (const [label, build] of [["0.4.0", "4.0.0"], ["0.5.0", "5.0.0"], ["0.6.0", "6.0.0"],
        ["0.7.0", "7.0.0"], ["0.7.1", "7.0.1"], ["0.7.2", "7.0.2"], ["0.7.3", "7.1.0"]]) {
      assert.ok(history.includes(label + (lang === "ru" ? " · Сборка " : " · Build ") + build));
    }
  }
});

test("the recorder pages match the current installer and keep old tools in history", async () => {
  for (const lang of languages) {
    const page = name => readFile(new URL(route(lang, name), output), "utf8");
    const home = await page("home");
    const features = await page("features");
    const download = await page("download");
    const guide = await page("docs");
    const label = lang === "ru" ? "Стабильный выпуск" : "Stable release";
    for (const html of [home, download]) {
      assert.equal(html.includes(label), stable);
      assert.equal(html.includes("Pre-release"), !stable);
    }
    for (const html of [home, features]) {
      assert.ok(html.includes((lang === "ru" ? "Скачать " : "Download ") + downloadTag.slice(1)));
    }
    for (const name of Object.keys(pages).filter(name => name !== "changelog")) {
      const html = await page(name);
      assert.doesNotMatch(html, /RTMPS?|WebSocket|Silune Camera|virtual camera|live stream|\bOBS\b|\bmixer\b|\bscenes\b|\bstreaming\b|\bTwitch\b|STUDIO-INTEROP|#(?:scenes|stream|camera)-/i, lang + "/" + name);
      assert.doesNotMatch(html, /виртуальн\S* камер|сцен[ауые]|эфир|трансляци|микшер|удалённое управление/i, lang + "/" + name);
    }
    if (release.version === "0.8.6" || stable) {
      assert.ok(guide.includes("NVIDIA") && guide.includes("AMD"));
      assert.ok(home.includes("/docs/" + guideName + "#" + (update102 ? "" : "edit-") + lang));
    }
    if (update102) {
      for (const html of [features, guide]) {
        assert.ok(html.includes(lang === "ru" ? "Настройки → Горячие клавиши" : "Settings → Shortcuts"));
      }
      assert.ok(guide.includes(lang === "ru" ? "Дополнительно" : "Advanced"));
      assert.ok(guide.includes(lang === "ru" ? "Настройки → Правила приложений" : "Settings → App rules"));
      assert.ok((await page("lab")).includes(lang === "ru" ? "десять раз" : "ten times"));
    }
  }
});

test("the public version determines clip playback, recovery and optional diagnostic instructions", async () => {
  for (const lang of languages) {
    const ru = lang === "ru";
    const page = name => readFile(new URL(route(lang, name), output), "utf8");
    const docs = await page("docs");
    const lab = await page("lab");
    const restore = ru ? "Клипы → Корзина → Восстановить" : "Clips → Trash → Restore";
    for (const html of [docs, await page("features")]) {
      assert.equal(html.includes(restore), update103);
    }
    assert.equal(lab.includes("/docs/" + guideName + "#board-" + lang), update103);
    assert.equal(lab.includes(ru ? "Перепрошить плату" : "Reflash board"), update103);
    if (update103) {
      assert.ok(docs.includes("/docs/" + guideName + "#" + lang));
      assert.ok(docs.includes(ru ? "Включить звук" : "Unmute"));
      assert.ok(docs.includes(ru ? "в другом проигрывателе" : "another player"));
      assert.ok(lab.includes(ru ? "нет образа" : "no firmware image"));
    } else if (update102) {
      assert.ok(docs.includes(ru ? "Воспроизвести" : "press Play"));
    }
  }
});

test("the public download matches a signed record and modified records are refused", async () => {
  const record = JSON.parse(await readFile(new URL("../docs/releases/v" + release.version + "/pupue.release.json", import.meta.url), "utf8"));
  checkRecord(release, record);
  assert.throws(() => checkRecord(release, { ...record, attacker: true }), /Invalid release signature/);
  assert.throws(() => checkRecord(release, { ...record, files: {} }));
  assert.throws(() => checkRecord(release, { ...record, signature: null }));
});

for (const [version, windowsVersion, channel] of [["0.8.0", "8.0.0", "preview"],
    ["0.9.9", "8.1.9", "preview"], ["1.0.0", "8.2.0", "stable"], ["1.0.1", "8.2.1", "stable"], ["1.0.2", "8.2.2", "stable"],
    ["1.0.3", "8.2.3", "stable"], ["1.0.4", "8.2.4", "stable"], ["1.0.5", "8.2.5", "stable"]])
test("only one correctly addressed MSI on the intended channel can advertise " + version, () => {
  const name = "Silune-" + version + "-windows-x64.msi";
  const files = { msi: { name, size: 12, sha256: "a".repeat(64) } };
  const base = "https://github.com/kyomi-ml/Silune/releases/";
  const { size, sha256 } = files.msi;
  const msi = { name, state: "uploaded", size, digest: "sha256:" + sha256,
    browser_download_url: base + "download/v" + version + "/" + name };
  const good = { tag_name: "v" + version, html_url: base + "tag/v" + version,
    published_at: release.publishedAt, draft: false, prerelease: channel === "preview", assets: [msi] };
  const { publishedAt, authenticode } = release;
  assert.deepEqual(releaseFromGitHub(good, version, authenticode), { version, windowsVersion, channel, publishedAt, authenticode, files });
  {
    const archiveTag = "v0.7.3";
    const archived = { ...good, tag_name: archiveTag, html_url: base + "tag/" + archiveTag, prerelease: true,
      assets: [{ ...msi, browser_download_url: base + "download/" + archiveTag + "/" + name }] };
    assert.throws(() => releaseFromGitHub(archived, version));
    assert.throws(() => releaseFromGitHub(archived, archiveTag.slice(1)));
  }
  for (const bad of [{ draft: true }, { prerelease: !good.prerelease }, { tag_name: "v0.0.0" }, { published_at: null },
    { assets: [] }, { assets: [msi, msi] }, { assets: [msi, { name: name + ".sha256" }] }])
    assert.throws(() => releaseFromGitHub({ ...good, ...bad }, version));
  for (const bad of [{ name: "Silune.exe" }, { size: 0 }, { state: "starter" }, { digest: "" },
    { digest: "sha256:123" }, { browser_download_url: "https://example.org" }])
    assert.throws(() => releaseFromGitHub({ ...good, assets: [{ ...msi, ...bad }] }, version));
});

test("responsive illustrations have local WebP variants and load only the selected model", async () => {
  for (const name of Object.keys(artwork)) {
    for (const width of widths(name)) {
      const bytes = await readFile(new URL("assets/" + file(name, width), output));
      assert.equal(bytes.toString("ascii", 8, 12), "WEBP");
      assert.ok(bytes.length < (width === 480 ? 100000 : 500000));
    }
  }
  for (const lang of languages) {
    const home = await readFile(new URL(route(lang, "home"), output), "utf8");
    const lab = await readFile(new URL(route(lang, "lab"), output), "utf8");
    assert.ok(lab.includes("ulx-480.webp 480w") && lab.includes("ulx.png"));
    assert.doesNotMatch(lab, /zowie(?:-\d+)?\.(?:png|webp)/);
    assert.ok(home.includes("studio-"+lang+".webp"));
    assert.ok(lab.includes("/blob/master/docs/LAB.md"));
    const performance = await readFile(new URL(route(lang, "benchmarks"), output), "utf8");
    assert.ok(performance.includes("/blob/master/docs/PERFORMANCE-7.md"));
    assert.ok(performance.includes("7.0.0 dev") && performance.includes("Chrome 159"));
  }
});
