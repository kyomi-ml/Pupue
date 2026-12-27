import de from "./locales/de.json" with { type: "json" };
import es from "./locales/es.json" with { type: "json" };
import fr from "./locales/fr.json" with { type: "json" };
import en from "./locales/en.json" with { type: "json" };
import pt from "./locales/pt.json" with { type: "json" };
import turkish from "./locales/tr.json" with { type: "json" };
import ja from "./locales/ja.json" with { type: "json" };
import ko from "./locales/ko.json" with { type: "json" };
import zh from "./locales/zh.json" with { type: "json" };
const catalogs = { en, de, es, fr, pt, tr: turkish, ja, ko, zh };
let current = "ru";
export function languageMode(choice, firstRun) {
  return choice ?? (firstRun ? "auto" : "ru");
}
export function language(choice, system = globalThis.navigator?.language) {
  const selected =
    choice === "auto" ? (system || "ru").toLowerCase().split("-")[0] : choice;
  current = Object.hasOwn(catalogs, selected)
    ? selected
    : selected === "ru" || !selected
      ? "ru"
      : "en";
  return current;
}
export function tr(value) {
  if (current === "ru" || typeof value !== "string") return value;
  const key = value.trim().replace(/\s+/g, " ");
  return Object.hasOwn(catalogs[current], key)
    ? value.replace(value.trim(), catalogs[current][key])
    : value;
}
export function displayLabel({ index, name, hz }) {
  const label =
    !name || /^Дисплей \d+$/.test(name)
      ? tr("Дисплей") + " " + index
      : name.replace(/(\d+) Гц$/, "$1 " + tr("Гц"));
  if (!hz || /\d+ (Гц|Hz)$/.test(name)) return label;
  return label + " · " + hz + " " + tr("Гц");
}
export function localFields(schema, lang) {
  return Object.fromEntries(
    schema.map((f) => [
      f.key,
      lang === "ru"
        ? f
        : {
            ...f,
            label: tr(f.label),
            hint: tr(f.label) + " · " + f.key,
          },
    ]),
  );
}
