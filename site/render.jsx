import { renderToStaticMarkup, renderToString } from "react-dom/server";
import { ArrowDownToLine, ArrowUpRight, ChevronRight, CirclePlay, Menu, X } from "lucide-react";
import { widgets } from "./widgets.jsx";
import { categories, devices, links, localize, pages, repo, source, types } from "./catalog.mjs";
import { information, resources } from "./details.mjs";

const downloadText = ["Download Silune", "Скачать Silune"];
const nav = ["features", "lab", "devices", "docs"];
const at = (choice, lang) => typeof choice === "string" ? choice : localize(lang, choice);

export function render({ lang, id }) {
  const ru = lang === "ru";
  const l = (words) => localize(lang, words);
  const t = (en, translation) => ru ? translation : en;
  const { asset, link } = links(lang, id);
  const device = devices.find((record) => "devices/" + record.slug === id);
  const tagline = t(
    "Test mouse input and edit profiles on Windows x64. Check an Arduino Leonardo connection or open Silune with the board unplugged.",
    "Проверяйте мышь и меняйте профили в Windows x64. Подключите Arduino Leonardo или откройте Silune без платы.",
  );
  const summary = device ? l(device.summary) : information[id] ? l(information[id].intro) : tagline;
  const title = id === "home" ? t("Silune · Mouse tools for Windows", "Silune · Инструменты для мыши в Windows") :
    l(pages[id]) + " · Silune";
  function Widget({ name }) {
    const Component = widgets[name];
    const html = renderToString(<Component lang={lang} id={id} />, { identifierPrefix: name });
    return <div data-widget={name} dangerouslySetInnerHTML={{ __html: html }} />;
  }
  function Locale() {
    return <a className="lang" href={link(id, ru ? "en" : "ru")} hrefLang={ru ? "en" : "ru"}
      aria-label={t("Переключить на русский", "Switch to English")}>{t("RU", "EN")}</a>;
  }
  function PageLink({ page }) {
    return <a href={link(page)} aria-current={page === id ? "page" : undefined}>{l(pages[page])}</a>;
  }
  function Logo() {
    return <a className="brand" href={link("home")}><img width="34" height="34" src={asset("mark.svg")} alt="" /> Silune</a>;
  }
  function Header() {
    return <header className="nav"><div className="wrap">
      <Logo />
      <nav className="navlinks" aria-label={t("Main", "Основное меню")}>
        {nav.map((page) => <PageLink key={page} page={page} />)}
      </nav>
      <div className="nav-end">
        <Locale />
        <a className="github" href={repo}>GitHub <ArrowUpRight /></a>
        <button type="button" className="icon-btn open-menu" aria-label={t("Open menu", "Открыть меню")}
          aria-haspopup="dialog" aria-expanded="false" aria-controls="menu" data-open="menu"><Menu /></button>
      </div>
      <dialog id="menu" aria-label={t("Navigation", "Навигация")}>
        <div className="dialog-head"><Logo /><button type="button" className="icon-btn" data-close=""
          aria-label={t("Close menu", "Закрыть меню")}><X /></button></div>
        <nav aria-label={t("Mobile menu", "Мобильное меню")}>
          {["download", ...nav, "benchmarks", "community"].map((page) => <PageLink key={page} page={page} />)}
          <a href={repo}>GitHub <ArrowUpRight /></a>
        </nav>
      </dialog>
    </div></header>;
  }
  function Footer() {
    const groups = [
      ["features", "devices", "lab", "benchmarks"],
      ["docs", "download", "changelog", "roadmap"],
      ["community", "privacy", "security"],
    ];
    return <footer><div className="wrap">
      <div className="foot-columns">
        <div><Logo /><p>{t("Open source software for Windows", "Открытое ПО для Windows")}</p></div>
        {groups.map((group) => <div key={group[0]}>{group.map((page) => <PageLink key={page} page={page} />)}</div>)}
      </div>
      <div className="legal">
        <a href={asset("LICENSE.txt")}>GPL-3.0-or-later</a>
        <a href={asset("LICENSES.txt")}>{t("Component licenses", "Лицензии компонентов")}</a>
        <a href={repo}>{t("Silune on GitHub", "Silune на GitHub")} <ArrowUpRight /></a>
      </div>
    </div></footer>;
  }
  function Film({ candidate = false }) {
    const key = candidate ? "film-6" : "film";
    const video = asset(candidate ? "silune-6.mp4" : "silune-5.mp4");
    const title = candidate ? t("Silune 6.0.0 · Local candidate", "Silune 6.0.0 · Локальный кандидат")
      : t("Silune 5.0.0 · Demo data", "Silune 5.0.0 · Тестовые данные");
    return <dialog id={key} aria-labelledby={key + "-name"}>
      <div className="dialog-head"><strong id={key + "-name"}>{title}</strong>
        <button type="button" className="icon-btn" data-close="" aria-label={t("Close video", "Закрыть видео")}><X /></button></div>
      <video src={video} controls playsInline preload="none" width="1920" height="1080"
        aria-label={title + t(" · Preview with sound", " · Показ со звуком")} />
      <details>
        <summary>{t("Video description", "Описание видео")}</summary>
        <p>{candidate ? t(
          "A 48-second preview of the local 6.0.0 build with sound. The film shows the desktop interface and Silune Lab using sample data.",
          "За 48 секунд ролик со звуком показывает интерфейс локальной сборки 6.0.0 и Silune Lab на тестовых данных.",
        ) : t(
          "An 18-second tour with music and click sounds, no speech. The camera pulls back from the ULX artwork. A cursor opens display settings, changes tabs and visits profile history and appearance before the Silune logo appears.",
          "Восемнадцать секунд с музыкой и щелчками, без речи. Камера отъезжает от картинки ULX. Указатель открывает настройки дисплея, меняет вкладки и переходит к истории профиля и оформлению. В финале появляется логотип Silune.",
        )}</p>
        <a className="text-link" href={video}>{t("Open MP4", "Открыть MP4")}</a>
      </details>
    </dialog>;
  }
  function MainActions() {
    return <div className="actions">
      <a className="button primary" href={link("download")}><ArrowDownToLine /> {l(downloadText)}</a>
      <button className="button secondary" type="button" data-open="film" aria-haspopup="dialog" aria-controls="film">
        <CirclePlay /> {t("Watch 5.0", "Смотреть 5.0")}</button>
      {id === "features" && <button className="button secondary" type="button" data-open="film-6"
        aria-haspopup="dialog" aria-controls="film-6">
        <CirclePlay /> {t("Preview 6.0", "Превью 6.0")}</button>}
    </div>;
  }
  function Hero() {
    return <section className="hero hero--product" data-hero="product" data-enter="">
      <div className="wrap">
        <div className="head">
          <h1>{t("Mouse diagnostics", "Диагностика мыши")}<br />{t("for Windows", "в Windows")}</h1>
          <div className="hero-intro"><p>{tagline}</p><MainActions /></div>
        </div>
        <Widget name="Showcase" />
      </div>
    </section>;
  }
  function Bottom() {
    return <section className="close section">
      <div className="wrap">
        <h2>{t("Silune for Windows", "Silune для Windows")}</h2>
        <p>{t("Choose the installer for a Start menu shortcut, or run the portable version from a folder.",
          "Выберите установщик для ярлыка в меню «Пуск» или запускайте портативную версию из папки.")}</p>
        <a className="button primary" href={link("download")}><ArrowDownToLine /> {l(downloadText)}</a>
      </div>
    </section>;
  }
  function Instrument() {
    return <section id="test" className="section bench">
      <div className="wrap"><Widget name="Trace" /></div>
    </section>;
  }
  function Download() {
    return <div className="wrap page">
      <h1>{t("Silune for Windows", "Silune для Windows")}</h1>
      <p className="intro">{t(
        "Both packages run on Windows x64 with Microsoft Edge WebView2. Open the latest stable release on GitHub and choose the file by extension.",
        "Для обоих вариантов нужна Windows x64 с Microsoft Edge WebView2. Откройте последний стабильный выпуск на GitHub и выберите файл по расширению.",
      )}</p>
      <div className="packages">
        <div><h2>{t("Installer", "Установщик")} <code>.msi</code></h2>
          <p>{t("Adds a Start menu shortcut. Close any running copy before upgrading and keep a backup of your profile.",
            "Создаёт ярлык в меню «Пуск». Перед обновлением закройте запущенную копию и сохраните резервную копию профиля.")}</p>
        </div>
        <div><h2>{t("Portable", "Архив")} <code>.zip</code></h2>
          <p>{t("Extract the entire archive and keep its files together. Version 5.0.0 and the Silune 6 candidate share your Windows profile settings.",
            "Распакуйте архив целиком и держите файлы вместе. Версия 5.0.0 и кандидат Silune 6 используют общий профиль текущего пользователя Windows.")}</p>
        </div>
      </div>
      <div className="actions">
        <a className="button primary" href={resources.release}>{t("Get the stable release", "Скачать стабильную версию")} <ArrowUpRight /></a>
        <a className="button secondary" href={link("security")}>{t("Verify a file", "Проверить файл")}</a>
      </div>
      <p className="fine">{t("The preview shows 5.0.0, whose installer is unsigned. The 6.0 roadmap describes work in progress.",
        "В ролике показана версия 5.0.0. У её установщика нет подписи издателя. План 6.0 описывает текущую разработку.")}</p>
    </div>;
  }
  function LabInfo() {
    return <div className="wrap reading">
      <h2>{t("Inside the grid", "Как устроен тест")}</h2>
      <p>{t(
        "Moves count pointer events. Presses count the start of a click or touch. Scrolling counts wheel events. The line shows up to 720 recent positions.",
        "Тест считает события движения, начала нажатия и прокрутки. Линия показывает до 720 последних положений указателя.",
      )}</p>
      <p>{t("The test pauses when you switch browser tabs. Clear the grid to erase its data. For USB reports on Windows, see the desktop CLI guide.",
        "При смене вкладки браузера тест приостанавливается. Чтобы удалить данные, очистите сетку. Отчёты USB для Windows описаны в справке CLI.")}</p>
      <a className="text-link" href={link("docs")}>{t("Read the guide", "Читать руководство")} <ChevronRight /></a>
    </div>;
  }
  function Features() {
    return <div className="wrap page">
      <h1>{t("The Silune editor", "Редактор Silune")}</h1>
      <p className="intro">{t("Preview the artwork with a mouse or trackpad. Drag to rotate it, change the lighting or open Profile. These controls affect only this page.",
        "Потяните мышью или трекпадом, чтобы повернуть иллюстрацию. Измените освещение или откройте профиль. Изменения видны только на странице.")}</p>
      <Widget name="Showcase" />
      <div className="reading">
        <h2>{t("The Windows app", "Возможности Windows-версии")}</h2>
        <p>{t(
          "Use Ctrl+K to search eight sections. Compare profile revisions and keep a draft when you switch tabs. In the 5.0.0 desktop editor, open Подключение for a one-time controller check.",
          "Ctrl+K ищет настройки в восьми разделах. Сравнивайте ревизии профиля и сохраняйте черновик при смене вкладок. В версии 5.0.0 откройте «Подключение» для разовой проверки контроллера.",
        )}</p>
        <p>{t(
          "A working session uses a compatible board, reads a region of the screen and supports automated mouse actions. The desktop editor can also run on its own.",
          "Рабочий сеанс использует совместимую плату, считывает область экрана и поддерживает автоматические действия мыши. Редактор можно открыть отдельно.",
        )}</p>
        <MainActions />
      </div>
    </div>;
  }
  function Benchmarks() {
    const rows = [
      [t("Frame p95", "Кадр p95"), "7.2", "7.6"],
      [t("Frame p99", "Кадр p99"), "15.6", "10.9"],
      [t("Longest frame", "Самый долгий кадр"), "116.8", "30.0"],
      [t("Click to next frame p95", "От клика до кадра p95"), "16.6", "17.7"],
    ];
    return <div className="wrap page">
      <h1>{t("Editor frame times", "Время кадра в редакторе")}</h1>
      <p className="intro">{t(
        "One 60-second run per build with 290 scripted clicks. Both runs used WebView2 159 at 888 × 576 with 100% Windows scaling.",
        "По одному прогону на версию. За 60 секунд тест подавал 290 программных кликов. В обоих случаях использовали WebView2 159, окно 888 × 576 и масштаб 100%.",
      )}</p>
      <table className="timings"><thead><tr>
        <th scope="col">{t("Time in ms", "Время в мс")}</th>
        <th scope="col">4.1.1-dev</th><th scope="col">5.0.0</th>
      </tr></thead>
      <tbody>{rows.map(([name, a, b]) => <tr key={name}>
        <th scope="row">{name}</th>
        {[a, b].map((s) => <td key={s}><span style={{ "--bar": Number(s) * 100 / Math.max(a, b) + "%" }}>
          {ru ? s.replace(".", ",") : s}</span></td>)}
      </tr>)}</tbody></table>
      <p>{t(
        "The longest frame fell to 30 ms. The p95 wait from click to next frame rose by 1.1 ms. The test measures browser animation callbacks and cannot establish physical mouse latency.",
        "Самый долгий кадр занял 30 мс. Показатель p95 от клика до следующего кадра вырос на 1,1 мс. Тест измеряет интервалы анимации браузера и не определяет задержку физической мыши.",
      )}</p>
      <p className="fine">{t("Each row scales its bars independently.", "У каждой строки свой масштаб.")}</p>
      <a className="text-link" href={resources.report}>{t("Read the full test report", "Полный отчёт о проверке")} <ArrowUpRight /></a>
    </div>;
  }
  function Hardware() {
    if (device) return <div className="wrap page">
      <a className="text-link" href={link("devices")}>{t("All devices", "Все устройства")}</a>
      <h1>{device.name}</h1>
      <p className="device-kind">{l(types[device.type])} · {l(categories[device.status])}</p>
      <div className="specs">
        <div>
          <p>{l(device.summary)}</p><p>{l(device.scope)}</p>
          <div className="actions">
            <a className="button secondary" href={l(device.source)}>{t("See source", "Источник")} <ArrowUpRight /></a>
            <a className="button primary" href={link("community")}>{t("Add a report", "Добавить отчёт")}</a>
          </div>
        </div>
        {device.illustration && <img src={asset(device.illustration)} alt={device.name} />}
      </div>
    </div>;
    return <div className="wrap page">
      <h1>{t("Device catalogue", "Каталог устройств")}</h1>
      <p className="intro">{t(
        "Find the model, then check what the team tested. Only a bench check records a result on real hardware.",
        "Найдите модель и посмотрите, что проверяла команда. Только отметка о стендовой проверке подтверждает результат на физическом устройстве.",
      )}</p>
      <Widget name="Directory" />
      <a className="text-link" href={link("community")}>{t("Add a device report", "Добавить отчёт об устройстве")} <ChevronRight /></a>
    </div>;
  }
  function Community() {
    return <div className="wrap page">
      <h1>{t("Device reports", "Отчёты об устройствах")}</h1>
      <p className="intro">{t(
        "Prepare a report here, then review it before posting on GitHub. Skip serial numbers, keys, paths, personal data and full profiles. The draft stays on this page.",
        "Составьте отчёт и проверьте его перед публикацией на GitHub. Исключите серийные номера, ключи, пути, личные данные и полные профили. Черновик останется на странице.",
      )}</p>
      <Widget name="Contribution" />
      <div className="reading">
        <h2>{t("Other ways to help", "Другие способы помочь")}</h2>
        <div className="actions">
          <a className="text-link" href={source("CONTRIBUTING.md")}>{t("Contributor guide", "Как участвовать")} <ArrowUpRight /></a>
          <a className="text-link" href={repo + "/issues/new/choose"}>{t("Open an issue", "Создать заявку")} <ArrowUpRight /></a>
          <a className="text-link" href={link("security")}>{t("Report a security issue", "Сообщить об уязвимости")} <ChevronRight /></a>
        </div>
      </div>
    </div>;
  }
  function Info() {
    const record = information[id];
    return <div className="wrap page">
      <h1>{l(record.title)}</h1>
      <p className="intro">{l(record.intro)}</p>
      <div className="info-list">{record.rows.map(([heading, body, snippet]) =>
        <article key={heading[0]}><h2>{l(heading)}</h2>
          <div><p>{l(body)}</p>{snippet && <code>{snippet}</code>}</div>
        </article>)}</div>
      <div className="actions">{record.links.map(([label, url]) =>
        <a key={l(label)} className="text-link" href={at(url, lang)}>{l(label)} <ArrowUpRight /></a>)}</div>
    </div>;
  }
  function Content() {
    switch (id) {
      case "home": return <><Hero /><Instrument /><Bottom /><Film /></>;
      case "features": return <><Features /><Film /><Film candidate /></>;
      case "lab": return <><Instrument /><LabInfo /></>;
      case "benchmarks": return <Benchmarks />;
      case "download": return <Download />;
      case "devices": return <Hardware />;
      case "community": return <Community />;
      default: return device ? <Hardware /> : <Info />;
    }
  }
  return "<!doctype html>\n" + renderToStaticMarkup(<html lang={lang} data-type="software" data-page={id}>
    <head>
      <meta charSet="utf-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <meta name="page-type" content="software" />
      <meta name="site-kind" content="software" />
      <meta name="theme-color" content="#08090b" />
      <title>{title}</title>
      <meta name="description" content={summary} />
      <meta property="og:title" content={title} />
      <meta property="og:type" content="website" />
      <meta property="og:description" content={summary} />
      <meta property="og:image" content={asset("overview.png")} />
      <meta name="twitter:card" content="summary_large_image" />
      <meta name="referrer" content="no-referrer" />
      <link rel="icon" href={asset("mark.svg")} type="image/svg+xml" />
      <link rel="alternate" hrefLang="en" href={link(id, "en")} />
      <link rel="alternate" hrefLang="ru" href={link(id, "ru")} />
      <link rel="stylesheet" href={asset("style.css")} />
      <script src={asset("client.js")} defer={true}></script>
    </head>
    <body>
      <a className="skip" href="#content">{t("Skip to content", "Перейти к содержанию")}</a>
      <Header />
      <main id="content"><Content /></main>
      <Footer />
    </body>
  </html>) + "\n";
}
