import { test } from "node:test";
import assert from "node:assert/strict";
import { language, tr, localFields } from "./locale.mjs";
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
