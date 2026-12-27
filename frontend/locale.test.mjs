import { test } from "node:test";
import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { displayLabel, language, languageMode, tr, localFields } from "./locale.mjs";
test("first run keeps Auto separate from the resolved system language", () => {
  const saved = languageMode(undefined, true);
  assert.equal(saved, "auto");
  assert.equal(language(saved, "en-US"), "en");
  assert.equal(language(languageMode(saved, false), "ja-JP"), "ja");
  assert.equal(languageMode("fr", true), "fr");
  assert.equal(languageMode(undefined, false), "ru");
});
test("native monitor names and offline saves follow the current locale", () => {
  language("en");
  assert.equal(displayLabel({ name: "Дисплей 2", index: 2, hz: 120 }), "Display 2 · 120 Hz");
  assert.equal(displayLabel({ name: "ZOWIE · 540 Гц", hz: 540 }), "ZOWIE · 540 Hz");
  assert.equal(displayLabel({ name: "Studio", hz: null }), "Studio");
  assert.equal(displayLabel({ name: "", index: 1 }), "Display 1");
  assert.equal(tr("Профиль сохранён. Рабочий сеанс выключен."), "Profile saved. The live session is off.");
  language("ru");
  assert.equal(displayLabel({ name: "ZOWIE · 540 Гц", hz: 540 }), "ZOWIE · 540 Гц");
});
test("Russian remains default on upgrade, system language on request", () => {
  assert.equal(language(undefined, "en-US"), "ru");
  assert.equal(language("auto", "ru-RU"), "ru");
  assert.equal(language("auto", "de-DE"), "de");
  language("en");
  assert.equal(tr("Проверить подключение"), "Check connection");
  assert.equal(tr(" Допустимо от "), " Allowed from ");
  assert.equal(tr("constructor"), "constructor");
  assert.equal(language("ru"), "ru");
  assert.equal(tr("Настройки"), "Настройки");
});
test("localization leaves schema names, values and labels intact", () => {
  const field = {
    key: "monitor",
    label: "Монитор",
    hint: "hint",
    choices: [0, 1],
  };
  const translated = localFields([field], language("en"));
  assert.equal(translated.monitor.label, "Monitor");
  assert.equal(field.label, "Монитор");
  assert.deepEqual(translated.monitor.choices, [0, 1]);
});

test("every advertised language has the full base catalog", async () => {
  const load = async (code) =>
    (await import("./locales/" + code + ".json", { with: { type: "json" } }))
      .default;
  const keys = Object.keys(await load("en"));
  for (const lang of ["en", "es", "fr", "de", "tr", "ja", "ko", "zh", "pt"]) {
    assert.equal(language("auto", lang + "-XX"), lang);
    const catalog = await load(lang);
    assert.deepEqual(Object.keys(catalog).sort(), [...keys].sort());
    for (const key of keys) assert.ok(catalog[key].trim());
  }
});

test("the base catalog includes literal UI messages", async () => {
  const folder = new URL("./", import.meta.url);
  const base = (await import("./locales/en.json", { with: { type: "json" } })).default;
  for (const file of await readdir(folder)) {
    if (!/\.(jsx|js)$/.test(file)) continue;
    const source = await readFile(new URL(file, folder), "utf8");
    for (const [, phrase] of source.matchAll(/\btr\(\s*"([^"]+)"/g)) {
      const key = phrase.trim().replace(/\s+/g, " ");
      if (/[а-яё]/i.test(key))
        assert.ok(Object.hasOwn(base, key), file + " · " + key);
    }
  }
});
