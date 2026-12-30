import { renderToStaticMarkup, renderToString } from "react-dom/server";
import { ArrowDownToLine, ArrowUpRight, ChevronRight, CirclePlay, Copy, Menu, X } from "lucide-react";
import { Illustration } from "./artwork.jsx";
import release from "./release.json" with { type: "json" };
import { DeviceList } from "./directory.jsx";
import { widgets } from "./widgets.jsx";
import { categories, devices, links, localize, pages, repo, route, source, types } from "./catalog.mjs";
import { edition, information, introduced, liveTools, resources, stable } from "./details.mjs";

const downloadText = ["Download " + edition, "Скачать " + edition];
const nav = ["features", "docs", "changelog", "roadmap"];
const at = (choice, lang) => typeof choice === "string" ? choice : localize(lang, choice);

export function render({ lang, id }) {
  const ru = lang === "ru";
  const host = "https://kyomi-ml.github.io/Silune/";
  const canonical = host + route(lang, id).replace(/index\.html$/, "");
  const social = host + "assets/social-preview.jpg";
  const l = (words) => localize(lang, words);
  const t = (en, translation) => ru ? translation : en;
  const { asset, link } = links(lang, id);
  const { files, version } = release;
  const studio = !release.archiveTag;
  const preview = !stable;
  const msiSize = (files.msi.size / 1e6).toLocaleString(lang, {
    minimumFractionDigits: 1, maximumFractionDigits: 1,
  }) + t(" MB", " МБ");
  const device = devices.find((record) => "devices/" + record.slug === id);
  const tagline = stable ? t(
    "Record a game, switch scenes on air or share a scene in a video call. Keep separate audio tracks for editing.",
    "Записывайте игру, меняйте сцены в эфире или показывайте их в видеозвонке. Сохраняйте отдельные звуковые дорожки для монтажа.",
  ) : studio ? t(
    "Record a window or display in MP4. Play the full mix or edit the game, other apps and microphone on separate tracks.",
    "Запишите окно или экран в MP4. Слушайте весь звук вместе или монтируйте игру, остальные приложения и микрофон на отдельных дорожках.",
  ) : t(
    "Choose a screen area and a colour. Connect a compatible Arduino Leonardo and use Silune Lab to check when clicks start and stop.",
    "Выберите область экрана и цвет. Подключите совместимую плату Arduino Leonardo и проверьте в Silune Lab, когда начинаются и прекращаются клики.",
  );
  const summary = device ? l(device.summary) : information[id] ? l(information[id].intro) : tagline;
  const title = id === "home" ? stable ? t("Silune · Screen recording and streaming for Windows", "Silune · Запись экрана и трансляции для Windows") :
    studio ? t("Silune · Screen recorder for Windows", "Silune · Запись экрана для Windows") :
    t("Silune · Colour trigger for Windows", "Silune · Цветовой триггер для Windows") :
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
          {["download", ...nav, "lab", "devices", "benchmarks", "community"].map((page) => <PageLink key={page} page={page} />)}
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
  function Film() {
    const key = "film";
    const video = asset("silune-short.mp4");
    const title = "Silune 1.0.0 · " + t("Demo data", "Тестовые данные");
    return <dialog id={key} aria-labelledby={key + "-name"}>
      <div className="dialog-head"><strong id={key + "-name"}>{title}</strong>
        <button type="button" className="icon-btn" data-close="" aria-label={t("Close video", "Закрыть видео")}><X /></button></div>
      <video src={video} controls playsInline preload="none" width="1920" height="1080"
        aria-label={title + t(" · Preview with sound", " · Показ со звуком")} />
      <details>
        <summary>{t("Video description", "Описание видео")}</summary>
        <p>{t(
          "This 15-second demo with sound shows Scenes, the clip editor, Recording, Mixer and Overview in Silune 1.0.0. All data is illustrative.",
          "В 15-секундном ролике со звуком показаны сцены, монтаж клипов, запись, микшер и обзор в Silune 1.0.0. Использованы демонстрационные данные.",
        )}</p>
        <div className="actions">
          <a className="text-link" href={video}>{t("Watch MP4 · 15 s", "Открыть MP4 · 15 с")}</a>
        </div>
      </details>
    </dialog>;
  }
  function MainActions() {
    return <><div className="actions">
      <a className="button primary" href={link("download")}><ArrowDownToLine /> {l(downloadText)}</a>
      <button className="button secondary" type="button" data-open="film" aria-haspopup="dialog" aria-controls="film">
        <CirclePlay /> {t("Watch demo · 15 s", "Смотреть демо · 15 с")}</button>
    </div>
    {preview && <p className="fine">{t(
      "The demo shows Silune 1.0.0 in development. Download version " + edition + " above.",
      "Демо показывает Silune 1.0.0 в разработке. Для скачивания доступна версия " + edition + ".",
    )}</p>}
    <div className="try-lab">
      <a className="text-link" href={link("docs")}>{t("Quick start", "Быстрый старт")} <ChevronRight /></a>
      <div className="mobile-copy"><CopyAction value={resources.msi}>
        {t("Copy Windows link", "Скопировать ссылку для Windows")} · {msiSize}
      </CopyAction></div>
    </div></>;
  }
  function CopyAction({ value, children }) {
    return <span className="copy-action">
      <button type="button" hidden className="text-link" data-copy={value}>
        <Copy /> {children}
      </button>
      <span role="status" />
    </span>;
  }
  function Hero() {
    return <section className="hero hero--product" data-hero="product" data-enter="">
      <div className="wrap">
        <div className="head">
          <h1>{stable ? t("Record & stream", "Запись и эфир") : studio ? t("Screen recorder", "Запись экрана") : t("Colour trigger", "Цветовой триггер")}<br />{t("for Windows", "для Windows")}</h1>
          <div className="hero-intro">
            {preview ? <a className="text-link" href={link("roadmap")}>
              {edition} Pre-release · {t("Road to 1.0.0", "Планы на 1.0.0")} <ChevronRight />
            </a> : <a className="text-link" href={link("changelog")}>
              {edition} · {t("Stable release", "Стабильный выпуск")} <ChevronRight />
            </a>}
            <p>{tagline}</p><MainActions />
          </div>
        </div>
        {studio && <div className="recorder">
          <picture><source type="image/webp" srcSet={asset("studio-" + lang + ".webp")} />
          <img src={asset("studio-" + lang + ".png")} width="1332" height="864" alt={t("Recording in the main Silune window", "Запись в главном окне Silune")} /></picture>
          <div className="reading">
            <h2>{t("Hear each source on its own", "Каждый источник отдельно")}</h2>
            <p>{introduced(8,3) ? t(
              "Give the game, voice chat and microphone their own channels. Silune automatically saves up to five inputs and a full mix for playback.",
              "Разделите игру, голосовой чат и микрофон в микшере. Silune автоматически сохранит до пяти отдельных дорожек и общий микс для просмотра.",
            ) : t(
              "Choose a window and split its sound from the rest of the system. Include the microphone only when you need it. Keep the mix for playback and use the individual tracks in your editor.",
              "Выберите окно и отделите его звук от остальных приложений. Подключите микрофон, если он нужен. Для просмотра оставьте общий микс, для монтажа выберите отдельные дорожки.",
            )}</p>
            <a className="text-link" href={source("docs/STUDIO.md") + "#" + lang}>{t("Recording guide", "Как записать видео")} <ArrowUpRight /></a>
          </div>
        </div>}
        {!studio && <Widget name="Showcase" />}
      </div>
    </section>;
  }
  function Compatibility() {
    return <section className="wrap evidence section">
      <h2>{t("Device support", "Поддержка устройств")}</h2>
      <p>{t("Each entry links to its evidence and the limits of the test.", "Откройте устройство, чтобы посмотреть условия проверки и источник данных.")}</p>
      <DeviceList lang={lang} id={id} />
      <a className="text-link" href={link("devices")}>{t("Filter devices", "Поиск по устройствам")} <ChevronRight /></a>
    </section>;
  }
  function Bottom() {
    return <section className="close section">
      <div className="wrap">
        <h2>{t("Silune for Windows", "Silune для Windows")}</h2>
        <p>{t("Install Silune on Windows x64 and open it from the Start menu.",
          "Установите Silune на Windows x64 и запустите приложение из меню «Пуск».")}</p>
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
      <h1>Silune {edition} {t("for Windows", "для Windows")}</h1>
      <p className="fine"><strong>{preview ? "Pre-release" : t("Stable release", "Стабильный выпуск")} · </strong>{t("Released ", "Выпуск от ")}
        <time dateTime={release.publishedAt}>{new Date(release.publishedAt).toLocaleDateString(
          ru ? "ru-RU" : "en-GB", { dateStyle: "long", timeZone: "UTC" },
        )}</time>
      </p>
      {release.archiveTag && <p className="fine">{t(
        "This archive preserves the original installer. The MSI and Windows show version " + version + ". If you already have this build, you can keep it.",
        "В архиве сохранён исходный установщик. В имени MSI и в Windows указана версия " + version + ". Если эта сборка уже установлена, обновлять её не нужно.",
      )}</p>}
      {studio && <p className="fine">{t(
        "Windows Installer shows build " + release.windowsVersion + " so it can upgrade older installations. ",
        "Для обновления старых установок Windows Installer использует номер сборки " + release.windowsVersion + ". ",
      )}<a href={source("docs/STUDIO.md") + "#" + lang}>{t("Recording guide", "Руководство по записи")}</a></p>}
      <p className="intro">{stable ? t(
        "Install Silune for your Windows account without administrator rights. One MSI includes the optional Windows 11 virtual camera. Installing that component from Recording needs separate administrator approval (UAC).",
        "Установите Silune для своей учётной записи Windows без прав администратора. В один MSI входит и виртуальная камера для Windows 11. Её установка из раздела «Запись» требует отдельного подтверждения UAC.",
      ) : introduced(8,4) ? t(
        "On Windows x64, open Silune from Start and choose a source. The Rust desktop records and plays clips in one window without a browser runtime.",
        "В Windows x64 откройте Silune через «Пуск» и выберите источник. Запись и просмотр клипов работают в одном окне на Rust без браузерного движка.",
      ) : introduced(8,1) ? t(
        "Open Silune from Start and select Recording in the main menu. You need Windows x64 and Microsoft Edge WebView2.",
        "Откройте Silune через «Пуск» и выберите «Запись» в главном меню. Для работы нужны Windows x64 и Microsoft Edge WebView2.",
      ) : studio ? t(
        "On Windows x64, open Silune Studio from Start to record without a controller. The profile editor uses Microsoft Edge WebView2. The colour trigger requires a compatible controller.",
        "В Windows x64 откройте Silune Studio через меню «Пуск». Для записи плата не нужна. Редактор профилей использует Microsoft Edge WebView2. Для цветового триггера нужна совместимая плата.",
      ) : t(
        "Requires Windows x64 and Microsoft Edge WebView2. Edit profiles and test your mouse and display offline. The trigger and single-pixel test require a compatible controller.",
        "Нужна Windows x64 с Microsoft Edge WebView2. Для редактирования профилей и проверки мыши и экрана плата не нужна. Для триггера и теста одного пикселя подключите совместимую плату.",
      )}</p>
      <aside className="signature">
        <p>{release.authenticode ? t(
          "Before installing, verify the Authenticode signature and SHA-256.",
          "Перед установкой проверьте подпись Authenticode и SHA-256.",
        ) : t(
          "The installer has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before running it.",
          "Установщик выпущен без подписи издателя Authenticode. До запуска проверьте SHA-256 и сведения о происхождении сборки на GitHub.",
        )}</p>
        <a className="text-link" href={link("security")}>{t("Verify a file", "Проверить файл")} <ChevronRight /></a>
      </aside>
      <div className="installer">
        <div>
          <h2>{t("Silune installer", "Установщик Silune")}</h2>
          <code>{files.msi.name}</code>
          <a className="button primary" href={resources.msi}>
            <ArrowDownToLine /> {t("Download MSI", "Скачать MSI")} · {msiSize}
          </a>
          <CopyAction value={resources.msi}>{t("Copy link", "Скопировать ссылку")}</CopyAction>
        </div>
        <div>
          <h2>SHA-256</h2>
          <code>{files.msi.sha256}</code>
          <CopyAction value={files.msi.sha256}>{t("Copy SHA-256", "Скопировать SHA-256")}</CopyAction>
        </div>
      </div>
      <p className="fine">{t("Before upgrading, close Silune and back up %LOCALAPPDATA%\\Pupue. After installation, open Silune from Start.", "Перед обновлением закройте Silune и сохраните копию папки %LOCALAPPDATA%\\Pupue. После установки откройте Silune из меню «Пуск».")}</p>
      <div className="actions">
        <a className="button secondary" href={resources.release}>{t("Release on GitHub", "Выпуск на GitHub")} <ArrowUpRight /></a>
        <a className="button secondary" href={link("docs")}>{t("Quick start", "Быстрый старт")}</a>
      </div>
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
      <h2>{t("Silune Lab on Windows", "Silune Lab в Windows")}</h2>
      <p>{t(
        "Choose 15 seconds in Mouse and move inside the grid. Test the buttons and wheel, save the result and compare it with another run. Export PDF, PNG, CSV or JSON from Reports.",
        "На вкладке «Мышь» выберите 15 секунд и двигайтесь внутри поля. Проверьте кнопки и колесо, сохраните результат и сравните со вторым тестом. В «Отчётах» можно выгрузить PDF, PNG, CSV или JSON.",
      )}</p>
      <p>{t(
        "The Lab 2.0 guide covers sample quality, private export, comparisons across mice and visual checks on a second display.",
        "В руководстве Lab 2.0 разобраны качество выборки, приватный экспорт, сравнение мышей и визуальная проверка второго монитора.",
      )}</p>
      <a className="text-link" href={source("docs/LAB.md")}>{t("Lab 2.0 guide", "Руководство Lab 2.0")} <ArrowUpRight /></a>
      <a className="text-link" href={link("download")}>{t("Silune for Windows", "Silune для Windows")} <ChevronRight /></a>
    </div>;
  }
  function Highlights() {
    const rows = [
      ["recording-active", t("Keep the last 30 seconds", "Сохраните последние 30 секунд"),
        t("Start instant replay before the match. Tap a key for a short clip or hold it for a longer one. Keep from 15 seconds to 20 minutes in the buffer.",
          "Включите мгновенный повтор до матча. Нажмите клавишу для короткого клипа или удерживайте её для длинного. Выберите от 15 секунд до 20 минут истории.")],
      introduced(8,6) ? ["clips", t("Cut a clip for sharing", "Смонтируйте клип"),
        t("Find a recording by game, date or tag. Trim the timeline, add subtitles and export a vertical MP4. Silune keeps the original.",
          "Найдите запись по игре, дате или тегу. Обрежьте её, добавьте субтитры и сохраните вертикальный MP4. Исходная запись останется на месте.")] :
      ["clips", t("Find a moment again", "Вернитесь к нужному моменту"),
        t("Open a recent clip or search a local folder by game, date or tag. Add favourites to an album. Your files stay on your PC.",
          "Откройте свежий клип или найдите запись по игре, дате и тегу. Соберите избранные моменты в альбом. Видео остаются на компьютере.")],
    ];
    return <section className="wrap highlights">{rows.map(([image,title,text])=>
      <div key={image} className="recorder">
        <picture><source type="image/webp" srcSet={asset(image+"-"+lang+".webp")}/>
          <img loading="lazy" src={asset(image+"-"+lang+".png")} alt={title} width="1332" height="864" /></picture>
        <div className="reading">
          {image==="clips"&&!introduced(8,4)&&<small>{t("Available in 0.8.4", "Доступно с 0.8.4")}</small>}
          <h2>{title}</h2><p>{text}</p>
          <a className="text-link" href={source("docs/STUDIO.md")+"#"+(image==="clips"&&introduced(8,6)?"edit-":"")+lang}>{t("Read the guide","Открыть руководство")} <ArrowUpRight/></a>
        </div>
      </div>)}</section>;
  }
  function LiveTools() {
    if (!stable) return null;
    return <section className="wrap info-list">
      {liveTools.map(([section, title, body]) =>
        <article key={section}><h2>{l(title)}</h2>
          <div><p>{l(body)}</p>
            <a className="text-link" href={source("docs/STUDIO.md") + "#" + section + "-" + lang}>
              {t("Read the guide", "Открыть руководство")} <ArrowUpRight />
            </a>
          </div>
        </article>)}
    </section>;
  }
  function Features() {
    return <>
      <div className="wrap page">
        <h1>{stable ? t("Recording and streaming", "Запись и эфир") : t("Recording in Silune","Запись в Silune")}</h1>
        <p className="intro">{tagline}</p>
        <MainActions />
      </div>
      <Highlights />
      <LiveTools />
      <div className="wrap reading">
        <h2 id="editor" tabIndex={-1}>{t("Check your setup", "Проверьте настройки")}</h2>
        <p>{t(
          "In Silune Lab, make a short test video without capturing your desktop. In Recording, choose a window and set the sound, quality and shortcuts. Press Ctrl+K to find a control.",
          "В Silune Lab создайте короткий тестовый ролик без захвата рабочего стола. В разделе «Запись» укажите окно, звук, качество и горячие клавиши. Для поиска нажмите Ctrl+K.",
        )}</p>
        {stable && <>
          <h2>{t("Make space for your voice", "Сделайте речь разборчивее")}</h2>
          <p>{t(
            "Choose the microphone as the ducking source for your game. When you speak, the game gets quieter in the mix. Its separate track stays at the original level for editing.",
            "В микшере выберите микрофон для приглушения игры. Пока вы говорите, игра станет тише в общем миксе. На отдельной дорожке сохранится исходная громкость.",
          )}</p>
          <h2>{t("Bring your OBS setup", "Перенесите настройки из OBS")}</h2>
          <p>{t(
            "Review the import report before copying a scene collection or video settings. Stream keys and plugins stay in OBS. Local WebSocket control is optional and off by default.",
            "Перед переносом коллекции сцен или настроек видео проверьте отчёт импорта. Ключи эфира и плагины останутся в OBS. Локальное управление через WebSocket по умолчанию выключено.",
          )}</p>
          <a className="text-link" href={source("docs/STUDIO-INTEROP.md")}>{t("Supported settings", "Поддерживаемые настройки")} <ArrowUpRight /></a>
        </>}
      </div>
    </>;
  }
  function Benchmarks() {
    const rows = [
      [t("First contentful paint", "Первое отображение содержимого"), [296, 268, 660], [310, 292, 352]],
      [t("Frame interval p95", "Интервал кадров p95"), [7, 7, 7], [7, 7, 7.1]],
      [t("Longest interval", "Самый долгий интервал"), [9.17, 7.1, 14], [13.9, 7.1, 14]],
      [t("Press to callback p50", "От нажатия до кадра p50"), [6.45, 6.1, 7.2], [6.55, 6.2, 8]],
      [t("Press to callback p95", "От нажатия до кадра p95"), [20, 17.6, 22.7], [23.95, 19.7, 31]],
    ];
    const format = (n) => n.toLocaleString(lang, { maximumFractionDigits: 2 });
    return <div className="wrap page">
      <h1>{t("Editor frame times", "Время кадра в редакторе")}</h1>
      <p className="intro">{t(
        "We ran the 6.0.0 editor and a development build of 7.0.0 offline in headless Chrome 159 on the same Windows PC. Each version ran 12 times at 1100 × 740, four times each at emulated pixel ratios of 1, 1.25 and 1.5.",
        "Редакторы 6.0.0 и тестовой сборки 7.0.0 открывали локально в Chrome 159 без графического окна на одном ПК с Windows. Для каждой версии выполнили 12 прогонов при 1100 × 740, по четыре с эмуляцией плотности пикселей 1, 1,25 и 1,5.",
      )}</p>
      <p className="fine">{t(
        "The bars show the median across runs. Each range gives the lowest and highest result in milliseconds.",
        "Полосы показывают медиану по прогонам. Под ней указаны минимальное и максимальное значения в миллисекундах.",
      )}</p>
      <table className="timings"><thead><tr>
        <th scope="col">{t("Time in ms", "Время в мс")}</th>
        <th scope="col">6.0.0</th><th scope="col">7.0.0 dev</th>
      </tr></thead>
      <tbody>{rows.map(([name, a, b]) => <tr key={name}>
        <th scope="row">{name}</th>
        {[a, b].map(([value, minimum, maximum], i) => <td key={i}>
          <span style={{ "--bar": value * 100 / Math.max(a[0], b[0]) + "%" }}>{format(value)}</span>
          <small>{format(minimum)}–{format(maximum)}</small>
        </td>)}
      </tr>)}</tbody></table>
      <p>{t(
        "Both versions had a median p95 frame interval of 7 ms during quick reversals. The development build took 14 ms longer to show content at the median. The ranges overlap. With 12 presses per run, p95 is the slowest press.",
        "При быстрых переключениях медиана p95 интервала кадров составила 7 мс у обеих версий. В тестовой сборке медиана первого отображения выросла на 14 мс. Диапазоны пересекаются. При 12 нажатиях за прогон p95 соответствует самому медленному нажатию.",
      )}</p>
      <p className="fine">{t(
        "The test used sample data and measured browser animation callbacks. EXE startup, WebView2 timing and physical device latency require separate checks. Each row has its own scale.",
        "В тесте использовали синтетические данные и измеряли вызовы анимации браузера. Для запуска EXE, WebView2 и задержки физического устройства нужны отдельные замеры. У каждой строки свой масштаб.",
      )}</p>
      <a className="text-link" href={source("docs/PERFORMANCE-7.md")}>{t("Method and results", "Методика и результаты")} <ArrowUpRight /></a>
      <a className="text-link" href={resources.report}>{t("5.0.0 archive", "Архив 5.0.0")} <ArrowUpRight /></a>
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
        {device.illustration && <Illustration name={device.illustration.split(".")[0]} asset={asset}
          alt={device.name} sizes="(max-width: 760px) 94vw, 600px" />}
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
      case "home": return <><Hero />{studio ? <><Highlights /><LiveTools /></> : <><Instrument /><Compatibility /></>}<Bottom /><Film /></>;
      case "features": return <><Features /><Film /></>;
      case "lab": return <><Instrument /><LabInfo /><div className="wrap"><Widget name="Showcase" /><div className="reading"><h2 id="editor" tabIndex={-1}>{t("Desktop controls","Настройки приложения")}</h2><p>{t("These device controls are optional. See the desktop guide for setup.", "Работа с устройствами включается по желанию. Порядок настройки описан в руководстве.")}</p><a className="text-link" href={source("docs/DESKTOP.md")}>{t("Desktop guide","Руководство")} <ArrowUpRight /></a></div></div><Compatibility /></>;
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
      <link rel="canonical" href={canonical} />
      <meta property="og:url" content={canonical} />
      <meta property="og:locale" content={ru ? "ru_RU" : "en_US"} />
      <meta property="og:image" content={social} />
      <meta property="og:image:width" content="1280" />
      <meta property="og:image:height" content="640" />
      <meta property="og:image:alt" content={t("Silune for Windows · Overview", "Silune для Windows · Обзор")} />
      <meta name="twitter:image" content={social} />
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
