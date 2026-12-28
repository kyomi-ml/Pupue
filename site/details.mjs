import { source, repo, hardwareReport, publicRelease } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };

const { version, files, authenticode } = release;
const download = repo + "/releases/download/v" + version + "/";

// Copy and links are translated together. Claims attached to a specific build
// stay versioned even when GitHub's latest release changes.
export const information = {
  docs: {
    title: ["Using Silune on Windows", "Работа с Silune в Windows"],
    intro: [
      "Start with the desktop editor. Keep the controller disconnected while you learn the controls.",
      "Начните с редактора на компьютере. На время знакомства можно оставить контроллер отключённым.",
    ],
    rows: [
      [["Open Silune " + version, "Открыть Silune " + version],
       ["The MSI adds Silune to Start. To run the editor offline, quit the tray session and run this command in the folder containing Silune.exe.",
        "Установщик добавит Silune в меню «Пуск». Для автономного запуска завершите сеанс в трее и выполните команду в папке с Silune.exe."],
       ".\\Silune.exe --silune"],
      [["Open the 5.0 editor", "Открыть редактор 5.0"],
       ["Extract the Windows ZIP into its own folder. In that folder, open PowerShell and run the command below.",
        "Распакуйте ZIP для Windows в отдельную папку, откройте в ней PowerShell и выполните команду ниже."],
       ".\\pupue.exe --silune"],
      [["Read board status", "Проверить подключение"],
       ["In the offline editor, open the connection menu to check the firmware and mouse once. This leaves the working session off.",
        "В автономном редакторе выберите «Подключение → Проверить подключение». Это разовая проверка прошивки и мыши. Рабочий сеанс останется выключенным."]],
      [["Save a profile", "Сохранить профиль"],
       ["Select a setting and choose Apply to save it. Use Profiles to compare revisions or import selected settings.",
        "Измените настройку и нажмите «Применить». В разделе «Профили» можно сравнить ревизии или импортировать выбранные параметры."]],
      [["Upgrade Silune", "Обновить Silune"],
       ["Quit Silune from the tray. Back up the entire profile folder and keep the previous installer for rollback.",
        "Завершите Silune через трей. Скопируйте папку профиля целиком и сохраните прежний установщик для возврата к предыдущей версии."],
       "%LOCALAPPDATA%\\Pupue"],
      ...(version.startsWith("7.") && !version.startsWith("7.0.") ? [
        [["Profiles from 7.0.x", "Профили из 7.0.x"],
         ["Silune checks the v5 profile seal before migration and writes v6 on save. To return to 7.0.x, restore your original backup.",
          "Silune проверяет печать профиля v5 перед переносом и записывает v6 при сохранении. Для возврата к 7.0.x восстановите исходную копию профиля."]],
      ] : []),
    ],
    links: [
      [["Silune Lab 2.0 guide", "Руководство Silune Lab 2.0"], source("docs/LAB.md")],
      [["Silune 7 guide", "Руководство Silune 7"], source("docs/SILUNE-7.md")],
      [["Silune 6 guide", "Руководство Silune 6"], source("docs/SILUNE-6.md")],
      [["5.0 archive", "Архив 5.0"], [repo + "/blob/v5.0.0/README.en.md", repo + "/blob/v5.0.0/docs/GUIDE.ru.md"]],
      [["See CLI commands", "Команды CLI"], [source("docs/CLI.en.md"), source("docs/CLI.ru.md")]],
      [["Get support", "Поддержка"], source("SUPPORT.md")],
    ],
  },
  changelog: {
    title: ["Windows releases", "Выпуски для Windows"],
    intro: [
      "Compare Windows releases and find the latest MSI installer on GitHub.",
      "Сравните версии для Windows и скачайте последнюю версию установщика MSI с GitHub.",
    ],
    rows: [
      ...(version.startsWith("7.") && !version.startsWith("7.0.") ? [
        [["Silune 7.1.0", "Silune 7.1.0"],
         ["The colour trigger is the only automation. Pointer movement and recoil controls were removed. Your trigger settings and saved profiles carry over. Keep a private copy before upgrading if you plan to return to an earlier release.",
          "Из автоматических функций остался цветовой триггер. Убраны наведение и компенсация отдачи. Параметры триггера и сохранённые профили переносятся. Перед обновлением сделайте личную копию для возврата к предыдущей версии."]],
      ] : []),
      ...(version.startsWith("7.") && !["7.0.0", "7.0.1"].includes(version) ? [
        [["Silune 7.0.2", "Silune 7.0.2"],
         ["Fixed extra clicks after a target disappears in the desktop Lab. In Pixel, expand the last-click row to compare the reset and the first blank frame for both passes.",
          "Исправлены лишние клики после исчезновения мишени в настольном Lab. На вкладке «Пиксель» раскройте строку последнего клика, чтобы сравнить время сброса и первого пустого кадра в обоих проходах."]],
      ] : []),
      ...(version.startsWith("7.") && version !== "7.0.0" ? [
        [["Silune 7.0.1", "Silune 7.0.1"],
         ["Resume after a board timeout from the editor or tray. With a configured board and XButton 2, open Pixel in the desktop Lab to check the center and boundary of the detection zone.",
          "После тайм-аута платы можно возобновить сеанс из окна или трея. В настольном Silune Lab появилась вкладка «Пиксель» для проверки центра и границы зоны с платой и XButton 2."]],
      ] : []),
      ...(version.startsWith("7.") ? [
        [["Silune 7.0.0", "Silune 7.0.0"],
         ["Run a 15-second mouse test from Overview, compare results in Lab 2.0 and inspect backups before restoring. This desktop edition works with an already configured board.",
          "Запустите проверку мыши за 15 секунд с обзора, сравните результаты в Lab 2.0 и проверьте состав копий до восстановления. Настольная версия работает с уже настроенной платой."]],
      ] : []),
      [["Silune 6.0.0", "Silune 6.0.0"],
       ["Test your mouse and display in Silune Lab, compare reports and pick a compact widget size. The Windows app now runs as Silune.exe. Existing profiles stay in their original folder.",
        "В Silune Lab можно проверить мышь и экран и сравнить отчёты. В настройках выбираются язык и размер виджета. Программа теперь запускается через Silune.exe. Профили остались в прежней папке."]],
      [["Silune 5.0.0 · 26 Dec 2026", "Silune 5.0.0 · 26 декабря 2026"],
       ["The editor gained eight sections, profile drafts, a compact view and a one-time connection check for Arduino Leonardo.",
        "В редакторе появились восемь разделов, черновики профилей, компактный режим и разовая проверка подключения Arduino Leonardo."]],
      [["Pupue 4.0.0", "Pupue 4.0.0"],
       ["This earlier release is the starting point for the tested MSI upgrade to 5.0.0. Keep a backup if you need to return to it.",
        "С этой версии проверен переход на 5.0.0 через MSI. Для возврата сохраните резервную копию профиля."]],
    ],
    links: [
      [["Get Silune " + version, "Скачать Silune " + version], repo + "/releases/tag/v" + version],
      [["Watch the 5.0 tour", "Видео версии 5.0"], repo + "/releases/download/v5.0.0/silune.mp4"],
      [["See all releases", "Все выпуски"], repo + "/releases"],
      [["Read the changelog", "История изменений"], source("CHANGELOG.md")],
    ],
  },
  roadmap: {
    title: ["Testing priorities", "Что ещё проверяем"],
    intro: [
      "These are areas where feedback helps us test Silune on more Windows setups.",
      "Отзывы помогут проверить работу Silune на разных конфигурациях Windows.",
    ],
    rows: [
      [["Setup and appearance", "Первый запуск и оформление"],
       ["Test the ten language options, bring an existing profile forward, check the last connection and adjust the widget size and sounds.",
        "Проверка десяти языков интерфейса, перенос профиля, результат последней проверки подключения, размер виджета и звуки."]],
      [["Silune Lab", "Лаборатория Silune"],
       ["Run mouse and display tests without a controller. Compare movement data, review the method and export reports for others to reproduce.",
        "Тесты мыши и экрана без контроллера. Сравнение движений, методика измерений и экспорт отчётов для повторной проверки."]],
      [["Device catalogue", "Каталог устройств"],
       ["Publish results for specific models, firmware versions and connection types. Short reports from other setups help define compatibility.",
        "Публикация результатов для конкретных моделей, версий прошивки и типов подключения. Короткие отчёты помогают уточнять совместимость."]],
      [["Release checks", "Проверка выпусков"],
       ["Exercise a clean install, profile restoration, an upgrade and a rollback on Windows before recommending a build.",
        "Проверка чистой установки, восстановления профиля, обновления и отката на Windows перед выпуском."]],
    ],
    links: [
      [["Propose a feature", "Предложить функцию"], repo + "/issues/new?template=feature_request.yml"],
      [["See past releases", "Прошлые выпуски"], repo + "/releases"],
    ],
  },
  privacy: {
    title: ["Where your data goes", "Где хранятся данные"],
    intro: [
      "The site includes its own fonts and images. You can try the interface without an account or a hardware connection.",
      "Шрифты и изображения загружаются вместе с сайтом. Для знакомства с интерфейсом учётная запись и подключение к плате не нужны.",
    ],
    rows: [
      [["Browser tests", "Тесты в браузере"],
       ["Test events stay in page memory. The grid reads pointer presses, motion and wheel events only after you start a test. Clear the test or reload the page to discard the trace.",
        "События хранятся в памяти страницы. Сетка учитывает нажатия, движения и прокрутку только после запуска теста. Для удаления траектории очистите тест или перезагрузите страницу."]],
      [["Contribution drafts", "Черновики отчётов"],
       ["Your draft stays on this page. The copy button writes it to your system clipboard. Only the text you choose to submit on GitHub goes into a public issue.",
        "Черновик остаётся на странице. Кнопка копирования помещает текст в системный буфер обмена. Публичная заявка появится, когда вы сами отправите её на GitHub."]],
      [["Windows profiles", "Профили Windows"],
       ["Silune stores profiles and reports locally. The profile folder keeps its original name for compatibility. Review exports and screenshots for private details before sharing them.",
        "Silune хранит профили и отчёты локально. Папка профиля сохранила прежнее имя для совместимости. Перед отправкой проверьте экспорт и снимки экрана на личные данные."],
       "%LOCALAPPDATA%\\Pupue"],
      [["External links", "Внешние ссылки"],
       ["GitHub serves downloads, documentation and issue forms under its own privacy policy. The site host may keep ordinary web request logs.",
        "Загрузки, документация и формы заявок размещены на GitHub, где действует его политика конфиденциальности. Сервер сайта может вести журнал веб-запросов."]],
    ],
    links: [
      [["Read desktop privacy notes", "Приватность приложения"], source("PRIVACY.md")],
      [["GitHub privacy policy", "Политика GitHub"], "https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement"],
    ],
  },
  security: {
    title: ["Verifying a download", "Проверка загрузки"],
    intro: authenticode ? [
      "Check the Authenticode signature on the installer, its checksum and GitHub build provenance.",
      "Проверьте подпись Authenticode установщика, контрольную сумму и сведения о происхождении сборки на GitHub.",
    ] : [
      "The " + version + " MSI has no Authenticode publisher signature. Verify its SHA-256 and GitHub build provenance before installing.",
      "Установщик MSI версии " + version + " выпущен без подписи издателя Authenticode. Перед установкой проверьте SHA-256 и сведения о происхождении сборки на GitHub.",
    ],
    rows: [
      [["Compare the SHA-256 digest", "Сверить SHA-256"],
       ["Open PowerShell in your download folder and run this command. True means the checksum matches. If you see False or an error, do not run the MSI.",
        "Откройте PowerShell в папке загрузки и выполните команду. Если результат True, контрольная сумма совпадает. При False или ошибке не запускайте MSI."],
       "(Get-FileHash .\\" + files.msi.name + " -Algorithm SHA256).Hash -eq '" + files.msi.sha256 + "'"],
      [["Check the build for " + version, "Проверить сборку " + version],
       ["Run this GitHub CLI command in the same folder to check the MSI against the Silune release workflow.",
        "В той же папке выполните команду GitHub CLI, чтобы убедиться, что MSI собран процессом выпуска Silune."],
       "gh attestation verify .\\" + files.msi.name + " --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml"],
      [["Older downloads · 5.0.0", "Архивный выпуск 5.0.0"],
       ["Run this GitHub CLI command in the folder containing the standalone 5.0.0 EXE. The build certificate records the original repository name, kyomi-ml/Pupue. Keep that name and the exact workflow revision in the command.",
        "Выполните команду GitHub CLI в папке с отдельным EXE версии 5.0.0. В сертификате сборки записано прежнее имя репозитория kyomi-ml/Pupue. Оставьте в команде это имя и точную ревизию сборки."],
       "gh attestation verify .\\pupue.exe --owner kyomi-ml --signer-workflow kyomi-ml/Pupue/.github/workflows/release.yml --source-digest 62851746815e8c15e58ad79496b2c399a93e0837"],
      [["Report a vulnerability privately", "Сообщить об уязвимости приватно"],
       ["Use GitHub's private security form. Omit keys, profiles, device serials and personal paths.",
        "Воспользуйтесь приватной формой GitHub. Исключите ключи, профили, серийные номера и личные пути."]],
    ],
    links: [
      [["Signed manifest", "Подписанный манифест"], source("docs/releases/v" + version + "/pupue.release.json")],
      [["Report privately", "Сообщить приватно"], repo + "/security/advisories/new"],
      [["Read the security policy", "Политика безопасности"], source("SECURITY.md")],
    ],
  },
};

export const resources = {
  report: source(hardwareReport),
  release: publicRelease,
  msi: download + files.msi.name,
};
