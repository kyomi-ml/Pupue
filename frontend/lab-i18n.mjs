import ru from "./locales/lab/ru.json" with { type: "json" };
import en from "./locales/lab/en.json" with { type: "json" };
import de from "./locales/lab/de.json" with { type: "json" };
import es from "./locales/lab/es.json" with { type: "json" };
import fr from "./locales/lab/fr.json" with { type: "json" };
import pt from "./locales/lab/pt.json" with { type: "json" };
import tr from "./locales/lab/tr.json" with { type: "json" };
import zh from "./locales/lab/zh.json" with { type: "json" };
import ja from "./locales/lab/ja.json" with { type: "json" };
import ko from "./locales/lab/ko.json" with { type: "json" };

export const labLocales = { ru, en, de, es, fr, pt, tr, zh, ja, ko };
const messages = Object.fromEntries(
  Object.entries(labLocales).map(([code, strings]) => [
    code,
    { ...en, ...strings },
  ]),
);
export function labMessages(lang) {
  return Object.hasOwn(messages, lang) ? messages[lang] : en;
}
