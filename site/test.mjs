import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile, stat } from "node:fs/promises";
import { categories, devices, filterDevices, languages, pages, route, types } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };
import { releaseFromGitHub } from "./release.mjs";
import { artwork, widths, file } from "./illustrations.mjs";

const output = new URL("dist/", import.meta.url);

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
      const current = "https://github.com/kyomi-ml/Silune/releases/download/v" + release.version + "/";
      for (const [, value] of html.matchAll(/ (?:href|src|data-copy)="([^"]+)"/g)) {
        if (value.startsWith(current)) assert.equal(value, current + release.files.msi.name, file.href);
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

test("the help page separates current Silune and legacy package names", async () => {
  for (const lang of languages) {
    const guide = await readFile(new URL(route(lang, "docs"), output), "utf8");
    assert.ok(guide.includes(".\\Silune.exe --silune"));
    assert.ok(guide.includes(".\\pupue.exe --silune"));
    assert.ok(guide.includes("%LOCALAPPDATA%\\Pupue"));
    assert.ok(guide.includes("/blob/master/docs/SILUNE-6.md"));
    const footer = guide.match(/<footer\b[^>]*>([\s\S]+?)<\/footer>/)?.[1];
    assert.match(footer, /Silune (on|на) GitHub/);
    assert.ok(footer.includes('href="https://github.com/kyomi-ml/Silune"'));
  }
});

test("the 5.0.0 attestation keeps the original workflow identity and build revision", async () => {
  for (const lang of languages) {
    const security = await readFile(new URL(route(lang, "security"), output), "utf8");
    assert.ok(security.includes("gh attestation verify .\\pupue.exe --owner kyomi-ml --signer-workflow kyomi-ml/Pupue/.github/workflows/release.yml --source-digest 62851746815e8c15e58ad79496b2c399a93e0837"));
    assert.ok(security.includes("gh attestation verify .\\" + release.files.msi.name + " --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml"));
    assert.ok(security.includes("https://github.com/kyomi-ml/Silune/security/advisories/new"));
  }
});

test("the 6.0.0 tour and image match the release, and old videos stay in the archive", async () => {
  const preview = await readFile(new URL("assets/silune-6.mp4", output));
  assert.ok(preview.equals(await readFile(new URL("../media/silune-6.mp4", import.meta.url))));
  for (const lang of languages) {
    const home = await readFile(new URL(route(lang,"home"),output),"utf8");
    for (const d of devices) assert.ok(home.includes(d.name) && home.includes(localLabel(d,lang)));
  }
  function localLabel(d,lang){return categories[d.status][lang==="ru"?1:0]}
  for (const asset of ["social-preview.jpg", "silune-short.mp4"]) {
    assert.ok((await readFile(new URL("assets/"+asset,output))).equals(await readFile(new URL("../media/"+asset,import.meta.url))));
  }
  const cover = await readFile(new URL("assets/overview.png", output));
  assert.ok(cover.equals(await readFile(new URL("../media/overview-6.png", import.meta.url))));
  for (const lang of languages) {
    for (const page of ["home", "features"]) {
      const html = await readFile(new URL(route(lang, page), output), "utf8");
      assert.equal(html.match(/<video /g)?.length, 1);
      assert.ok(html.includes('silune-6.mp4"'));
      assert.doesNotMatch(html, /silune-5\.mp4|candidate|кандидат/i);
    }
    const history = await readFile(new URL(route(lang, "changelog"), output), "utf8");
    assert.ok(history.includes("/releases/download/v5.0.0/silune.mp4"));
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
  const url = "https://github.com/kyomi-ml/Silune/releases/download/v" + version + "/" + name;
  for (const lang of languages) {
    const html = await readFile(new URL(route(lang, "download"), output), "utf8");
    assert.ok(html.includes("github.com/kyomi-ml/Silune/releases/latest"));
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

test("only a stable release with one complete, correctly addressed MSI can update the site", () => {
  const { version, files } = release;
  const base = "https://github.com/kyomi-ml/Silune/releases/";
  const { name, size, sha256 } = files.msi;
  const msi = { name, state: "uploaded", size, digest: "sha256:" + sha256,
    browser_download_url: base + "download/v" + version + "/" + name };
  const good = { tag_name: "v" + version, html_url: base + "tag/v" + version,
    published_at: release.publishedAt, draft: false, prerelease: false, assets: [msi] };
  assert.deepEqual(releaseFromGitHub(good, version, release.authenticode), release);
  for (const bad of [{ draft: true }, { prerelease: true }, { tag_name: "v0.0.0" }, { published_at: null },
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
    assert.ok(home.includes("ulx-480.webp 480w") && home.includes("ulx.png"));
    assert.doesNotMatch(home, /zowie(?:-\d+)?\.(?:png|webp)/);
    const lab = await readFile(new URL(route(lang, "lab"), output), "utf8");
    assert.ok(lab.includes("/blob/master/docs/LAB.md"));
    const performance = await readFile(new URL(route(lang, "benchmarks"), output), "utf8");
    assert.ok(performance.includes("/blob/master/docs/PERFORMANCE-7.md"));
    assert.ok(performance.includes("7.0.0 dev") && performance.includes("Chrome 159"));
  }
});
