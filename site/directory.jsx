import { useEffect, useState } from "react";
import { ArrowUpRight, Check, ChevronRight, Copy, Cpu, Monitor, Mouse, Search, Usb } from "lucide-react";
import { categories, devices, filterDevices, links, localize, repo } from "./catalog.mjs";

const icons = { board: Cpu, shield: Usb, mouse: Mouse, display: Monitor };

export function DeviceList({ lang, id, results = devices }) {
  const { link } = links(lang, id);
  return <ul className="device-list">
      {results.map((device) => {
        const Icon = icons[device.type];
        return <li key={device.slug}>
          <a href={link("devices/" + device.slug)}>
            <Icon />
            <strong>{device.name}</strong>
            <span>{localize(lang, categories[device.status])}</span>
            <ChevronRight />
          </a>
        </li>;
      })}
    </ul>;
}

export function Directory({ lang, id }) {
  const t = (en, ru) => lang === "ru" ? ru : en;
  const [query, change] = useState("");
  const [status, choose] = useState("");
  const results = filterDevices(query, status);
  return <div className="directory">
    <div className="fields">
      <label>{t("Search by model or type", "Поиск по модели или типу")}
        <span className="lookup"><Search />
          <input type="search" maxLength="96" value={query} onChange={(e) => change(e.target.value)} />
        </span>
      </label>
      <label>{t("Evidence", "Основание")}
        <select value={status} onChange={(e) => choose(e.target.value)}>
          <option value="">{t("All records", "Все записи")}</option>
          {Object.entries(categories).map(([v, words]) => <option key={v} value={v}>{localize(lang, words)}</option>)}
        </select>
      </label>
    </div>
    <div className="result-total" role="status">{t("Devices", "Устройства")} · {results.length} / {devices.length}</div>
    <DeviceList lang={lang} id={id} results={results} />
    {!results.length && <div className="empty">
      <p>{t("No matching device. Try a shorter model name or another filter.", "Устройство не найдено. Сократите название модели или измените фильтр.")}</p>
      <button className="button secondary" onClick={() => {change(""); choose("");}}>
        {t("Clear filters", "Сбросить фильтры")}</button>
    </div>}
  </div>;
}

export function Contribution({ lang }) {
  const t = (en, ru) => lang === "ru" ? ru : en;
  // An unhydrated HTML form would otherwise default to a GET request with
  // all answers in the URL. Keep the fields inert until the local handler owns it.
  const [ready, setReady] = useState(false);
  useEffect(() => { setReady(true); }, []);
  const [draft, setDraft] = useState("");
  const [result, setResult] = useState("");
  const [error, fail] = useState("");
  const fields = [
    ["model", t("Manufacturer and model", "Производитель и модель"), 96],
    ["version", t("Silune version", "Версия Silune"), 36],
    ["windows", t("Windows version", "Версия Windows"), 48],
    ["connection", t("Connection and firmware", "Подключение и прошивка"), 100],
    ["steps", t("Steps to repeat", "Шаги для повтора"), 700],
    ["observed", t("Expected and observed behaviour", "Ожидаемый и фактический результат"), 700],
  ];
  function prepare(e) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    const lines = [];
    for (const [key, title] of fields) {
      const value = data.get(key).trim();
      if (!value || /(?:[a-z]:[\\/]|@|:\/\/|\\\\|[0-9a-f]{24,}|serial\s*[=:])/iu.test(value)) {
        fail(key);
        e.currentTarget.elements.namedItem(key).focus();
        return;
      }
      lines.push("### " + title + "\n\n" + value);
    }
    fail("");
    setResult("");
    setDraft(lines.join("\n\n"));
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(draft);
      setResult(t("Copied", "Скопировано"));
    } catch {
      setResult(t("Select the text and copy it manually.", "Выделите текст и скопируйте вручную."));
    }
  }
  return <div className="contribution">
    <form onSubmit={prepare} onInput={() => {fail(""); setDraft(""); setResult("");}} autoComplete="off">
      <div className="fields">
        {fields.map(([key, title, size]) => {
          const Field = size > 200 ? "textarea" : "input";
          return <label key={key}>{title}
            <Field disabled={!ready} name={key} maxLength={size} required aria-invalid={error === key} />
            {error === key && <span className="error" role="alert">
              {t("Enter a description. Remove emails, paths, links and identifiers.", "Добавьте описание. Удалите адреса, пути, ссылки и идентификаторы.")}
            </span>}
          </label>;
        })}
      </div>
      <button disabled={!ready} className="button primary">{t("Prepare draft", "Составить черновик")} <Check /></button>
      {!ready && <p>{t("Enable JavaScript to prepare a draft in this browser.", "Для локального черновика включите JavaScript в браузере.")}</p>}
    </form>
    {draft && <div className="draft" aria-live="polite">
      <label>{t("Review before sharing", "Проверьте перед отправкой")}<textarea value={draft} readOnly rows="9" /></label>
      <p>{t("Copy each answer into the GitHub form. You choose when to submit it.", "Перенесите ответы в поля формы GitHub и отправьте её, когда будете готовы.")}</p>
      <div className="actions">
        <button className="button secondary" onClick={copy}><Copy />{t("Copy draft", "Копировать")}</button>
        <a className="button primary" href={repo + "/issues/new?template=device.yml"} target="_blank" rel="noopener noreferrer">
          {t("Open GitHub form", "Открыть форму GitHub")} <ArrowUpRight /></a>
      </div>
      <span role="status">{result}</span>
    </div>}
  </div>;
}
