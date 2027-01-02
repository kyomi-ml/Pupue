// Device claims in one place. A drawing, a reference setup and a bench test
// have distinct meanings. Keep the labels paired with their evidence.
export const repo = "https://github.com/kyomi-ml/Silune";
export const source = (path) => repo + "/blob/master/" + path;
// GitHub records the invoking workflow ref. The 1.0.2 release was retried
// from master with the original tag and a corrected release notes template.
export const verificationSource = (version) => version === "1.0.2"
  ? "--source-ref refs/heads/master --source-digest d379b8a15d8eaf398a58935549388e72c052f197"
  : "--source-ref refs/tags/v" + version;
export const hardwareReport = "docs/engineering/QA-5.0.0.md";
export const languages = ["en", "ru"];
export const localize = (lang, words) => words[lang === "ru" ? 1 : 0];
export const categories = {
  checked: ["Bench check", "Проверено на стенде"],
  reference: ["Reference setup", "Базовая конфигурация"],
  artwork: ["Illustration only", "Только иллюстрация"],
};
export const types = {
  board: ["Controller", "Контроллер"],
  shield: ["USB adapter", "USB-адаптер"],
  mouse: ["Mouse", "Мышь"],
  display: ["Display", "Монитор"],
};
const baseline = ["README.en.md", "README.md"].map((file) => repo + "/blob/v0.5.0/" + file);
const reports = [source(hardwareReport), source(hardwareReport)];
export const devices = [
  {
    slug: "leonardo", name: "Arduino Leonardo", type: "board", status: "checked",
    source: reports,
    summary: [
      "Silune 5.0.0 read the mouse state on firmware v8, build 26969, over RawHID v5. The bench recorded XButton 2 starting and ending a hold while the controller was stopped.",
      "Silune 5.0.0 прочитал состояние мыши на прошивке v8, сборка 26969, через RawHID v5. В режиме STOP стенд зафиксировал нажатие и отпускание XButton 2.",
    ],
    scope: [
      "133 replies, including 50 while the button was down. This check covers one board and one build. Firmware recovery and live USB removal remain untested.",
      "133 ответа, из них 50 во время удержания. Проверены одна плата и одна сборка. Восстановление прошивки и отключение USB во время работы ещё не проверяли.",
    ],
  },
  {
    slug: "usb-host-shield", name: "USB Host Shield 2.0", type: "shield", status: "reference",
    source: baseline,
    summary: [
      "The documented setup connects a USB mouse to Arduino Leonardo through this adapter.",
      "В базовой конфигурации этот адаптер соединяет USB-мышь и Arduino Leonardo.",
    ],
    scope: [
      "The 5.0.0 report identifies the controller firmware. Compatibility across adapter revisions is still open.",
      "В отчёте 5.0.0 указана прошивка контроллера. Совместимость разных ревизий адаптера ещё предстоит проверить.",
    ],
  },
  {
    slug: "rival-3", name: "SteelSeries Rival 3", type: "mouse", status: "reference",
    source: baseline,
    summary: [
      "The project's reference mouse pairs with Arduino Leonardo and USB Host Shield 2.0.",
      "Базовая мышь проекта используется с Arduino Leonardo и USB Host Shield 2.0.",
    ],
    scope: [
      "This entry describes the original setup. Other generations and wireless variants need separate reports.",
      "Здесь описана исходная конфигурация. Для других поколений и беспроводных моделей нужны отдельные отчёты.",
    ],
  },
  {
    slug: "ulx", name: "Finalmouse ULX", type: "mouse", status: "artwork",
    source: baseline, illustration: "ulx.png",
    summary: [
      "The mouse appears in the Silune artwork. Seeing the image does not identify a connected mouse.",
      "Эта мышь изображена в Silune. По картинке нельзя определить подключённую модель.",
    ],
    scope: [
      "We need a reproducible test on physical hardware before marking a model as checked.",
      "Для отметки о проверке нужен воспроизводимый тест на физическом устройстве.",
    ],
  },
  {
    slug: "xl2586x", name: "ZOWIE XL2586X", type: "display", status: "artwork",
    source: baseline, illustration: "zowie.png",
    summary: [
      "The 540 Hz monitor illustrates the display settings. Windows provides the active display mode.",
      "Монитор на 540 Гц иллюстрирует настройки экрана. Текущий видеорежим сообщает Windows.",
    ],
    scope: [
      "Display refresh and screen capture are separate measurements. The illustration establishes neither.",
      "Частота обновления экрана и частота захвата измеряются отдельно. Иллюстрация не подтверждает эти значения.",
    ],
  },
];
export function filterDevices(query, status = "") {
  const clean = (s) => s.normalize("NFKC").toLowerCase().replace(/[\p{P}\s]+/gu, "");
  const target = clean(query);
  return devices.filter((d) => (!status || status === d.status) &&
    clean([d.name, ...types[d.type], d.slug].join(" ")).includes(target));
}
export const pages = {
  home: ["Silune", "Silune"],
  download: ["Download", "Загрузка"],
  features: ["Features", "Возможности"],
  lab: ["Lab", "Лаборатория"],
  devices: ["Devices", "Устройства"],
  benchmarks: ["Benchmarks", "Измерения"],
  docs: ["Docs", "Справка"],
  changelog: ["Changelog", "Изменения"],
  roadmap: ["Roadmap", "Планы"],
  privacy: ["Privacy", "Приватность"],
  security: ["Security", "Безопасность"],
  community: ["Community", "Сообщество"],
};
for (const d of devices) pages["devices/" + d.slug] = [d.name, d.name];

export function route(lang, id) {
  if (!Object.hasOwn(pages, id) || !languages.includes(lang)) throw Error("Unknown site route");
  return (lang === "ru" ? "ru/" : "") + (id === "home" ? "" : id + "/") + "index.html";
}

export function links(lang, view) {
  const root = "../".repeat(route(lang, view).split("/").length - 1);
  return {
    link: (id, locale = lang) => root + route(locale, id),
    asset: (name) => root + "assets/" + name,
  };
}
