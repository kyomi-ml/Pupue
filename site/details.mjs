import { source, repo, hardwareReport } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };

// GitHub uses the archive tag. Windows, signed files and attestations retain
// the original version. A fresh stable sync has no archiveTag.
const { version, files, authenticode, archiveTag } = release;
const studio = !archiveTag;
export const introduced = (minor, patch) => {
  const [a, b, c] = version.split(".").map(Number);
  return studio && (a > 0 || b > minor || (b === minor && c >= patch));
};
const tag = archiveTag ?? "v" + version;
export const edition = tag.slice(1);
const download = repo + "/releases/download/" + tag + "/";
const publicRelease = repo + "/releases/tag/" + tag;

// Copy and links are translated together. Claims attached to a specific build
// stay versioned even when GitHub's latest release changes.
export const information = {
  docs: {
    title: ["Using Silune on Windows", "Работа с Silune в Windows"],
    intro: introduced(8, 1) ? [
      "Open Silune from Start and select Recording. Test the encoder in Silune Lab without capturing your screen or microphone.",
      "Откройте Silune через «Пуск» и выберите «Запись». В Silune Lab можно проверить кодировщик без захвата экрана и микрофона.",
    ] : studio ? [
      "Open Studio from Start to record without a controller. You can also launch it from the Silune editor.",
      "Чтобы вести запись без контроллера, откройте Studio в меню «Пуск». В неё можно перейти и из редактора Silune.",
    ] : [
      "Start with the desktop editor. Keep the controller disconnected while you learn the controls.",
      "Начните с редактора на компьютере. На время знакомства можно оставить контроллер отключённым.",
    ],
    rows: [
      ...(studio ? [
        [["Record a window", "Записать окно"],
         ["Select a window, choose your audio sources and press Record. After stopping, open the output folder to play your MP4.",
          "Выберите окно и источники звука. Начните запись. После остановки откройте папку с готовым MP4."],
          ...(introduced(8, 1) ? [] : [".\\Silune.exe --studio"])],
        ...(introduced(8, 4) ? [
          [["Watch a recent clip", "Посмотреть недавний клип"],
           ["Open Clips, select a video and press Play. The player starts muted. Use Add to index a local folder. Files stay where they are.",
            "В «Клипах» выберите видео и нажмите «Воспроизвести». Звук вначале выключен. Для импорта локальной папки нажмите «Добавить». Файлы останутся на месте."]],
          [["Test your GPU", "Проверить видеокарту"],
           ["Select an adapter in Recording and run the GPU test in Silune Lab. Try automatic selection or choose CPU if the encoder is unavailable.",
            "Выберите видеокарту в разделе «Запись» и проверьте её в Silune Lab. Если кодировщик недоступен, попробуйте автоматический выбор или CPU."]],
        ] : []),
        ...(introduced(8, 3) ? [
          [["Record a voice chat separately", "Записать голосовой чат отдельно"],
           ["Select the application sound only. Open Mixer, choose Apps and devices, then add your chat app. Add the microphone if needed. Recording the whole desktop audio at the same time would duplicate the chat.",
            "Выберите звук только приложения. В микшере откройте «Программы и устройства» и добавьте приложение голосового чата. При желании включите микрофон. Системный звук уже содержит чат, поэтому эти варианты нельзя объединить."]],
        ] : []),
        ...(introduced(8, 2) ? [
          [["Save a clip", "Сохранить клип"],
           ["In Recording, open Instant replay and choose the duration. Enable Save full session for a continuous copy. Select Apply and start the buffer. Save clips or add markers below the timer.",
            "В разделе «Запись» откройте «Мгновенный повтор» и выберите длительность. Если нужна полная копия, включите «Сохранять весь сеанс». Примените настройки и запустите буфер. Кнопки клипа и метки появятся под таймером."]],
        ] : []),
        [["Separate audio tracks", "Разделить звук"],
         ["Select an app and the rest of the system, then add a microphone if needed. Players use the mix. Your editor can use the separate sources instead.",
          "Разделите звук приложения и остальной системы. При необходимости добавьте микрофон. Проигрыватель откроет общий микс, а для монтажа доступны отдельные источники."]],
      ] : []),
      [["Open Silune " + edition, "Открыть Silune " + edition],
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
      ...(studio ? [[["Studio guide", "Руководство по Studio"], source("docs/STUDIO.md")]] : []),
      [["Silune Lab 2.0 guide", "Руководство Silune Lab 2.0"], source("docs/LAB.md")],
      [["Silune 7 guide", "Руководство Silune 7"], source("docs/SILUNE-7.md")],
      [["Silune 6 guide", "Руководство Silune 6"], source("docs/SILUNE-6.md")],
      [["0.5.0 archive", "Архив 0.5.0"], [repo + "/blob/v0.5.0/README.en.md", repo + "/blob/v0.5.0/docs/GUIDE.ru.md"]],
      [["See CLI commands", "Команды CLI"], [source("docs/CLI.en.md"), source("docs/CLI.ru.md")]],
      [["Get support", "Поддержка"], source("SUPPORT.md")],
    ],
  },
  changelog: {
    title: ["Windows releases", "Выпуски для Windows"],
    intro: [
      "Versions below 1.0 are previews. Windows uses a separate build number so it can upgrade older installations.",
      "Версии до 1.0 предварительные. Для обновления старых установок в Windows используется отдельный номер сборки.",
    ],
    rows: [
      ...(introduced(8, 4) ? [
        [["Silune 0.8.4 · Clips and GPU selection", "Silune 0.8.4 · Клипы и выбор GPU"],
         ["Preview a frame, record and open a recent clip from the overview. Find local videos by date, tag, game or album. Test a specific hardware encoder in Silune Lab.",
          "Проверьте кадр, запишите видео и откройте результат с главной. Находите ролики по дате, тегу, игре или альбому. Проверяйте выбранный аппаратный кодировщик в Silune Lab."]],
      ] : []),
      ...(introduced(8, 3) ? [
        [["Silune 0.8.3 · Audio mixer", "Silune 0.8.3 · Микшер"],
         ["Mix up to five sources into six tracks. Choose app audio and microphone controls in the main window. The bottom bar keeps recording controls within reach.",
          "Объедините до пяти источников в шесть дорожек. Выберите звук приложений и настройте микрофон в главном окне. Управление записью доступно на нижней панели."]],
      ] : []),
      ...(introduced(8, 2) ? [
        [["Silune 0.8.2 · Instant replay", "Silune 0.8.2 · Мгновенный повтор"],
         ["Keep the last 15 seconds to 20 minutes. Save clips, add markers or keep the entire recording with separate audio tracks.",
          "Сохраняйте последние 15 секунд или до 20 минут видео. Добавляйте метки, сохраняйте клипы и весь сеанс с раздельным звуком."]],
      ] : []),
      ...(introduced(8, 1) ? [
        [["Silune 0.8.1 · Capture controls", "Silune 0.8.1 · Управление записью"],
         ["Crop a window, save a PNG, switch windows while paused and adjust bitrate and FPS. Use Shortcuts at the bottom of Recording. Lab and recording share one window.",
          "Обрезайте кадр, сохраняйте PNG, переключайте окна на паузе и задавайте битрейт и FPS. Горячие клавиши находятся внизу раздела «Запись». Запись и Lab работают в одном окне."]],
      ] : []),
      ...(studio ? [
        [["Silune 0.8.0 · Studio", "Silune 0.8.0 · Studio"],
         ["Record an application window or a display in MP4, pause without splitting the file and save separate audio tracks. You can test the encoder with generated video.",
          "Записывайте окно или экран в MP4 с отдельными звуковыми дорожками. Пауза сохраняет всё в одном файле. Для проверки кодировщика есть тестовое видео."]],
      ] : []),
      [["Silune 0.7.3 · Build 7.1.0", "Silune 0.7.3 · Сборка 7.1.0"],
         ["The colour trigger is the only automation. Pointer movement and recoil controls were removed. Your trigger settings and saved profiles carry over. Keep a private copy before upgrading if you plan to return to an earlier release.",
          "Из автоматических функций остался цветовой триггер. Убраны наведение и компенсация отдачи. Параметры триггера и сохранённые профили переносятся. Перед обновлением сделайте личную копию для возврата к предыдущей версии."]],
      [["Silune 0.7.2 · Build 7.0.2", "Silune 0.7.2 · Сборка 7.0.2"],
         ["Fixed extra clicks after a target disappears in the desktop Lab. In Pixel, expand the last-click row to compare the reset and the first blank frame for both passes.",
          "Исправлены лишние клики после исчезновения мишени в настольном Lab. На вкладке «Пиксель» раскройте строку последнего клика, чтобы сравнить время сброса и первого пустого кадра в обоих проходах."]],
      [["Silune 0.7.1 · Build 7.0.1", "Silune 0.7.1 · Сборка 7.0.1"],
         ["Resume after a board timeout from the editor or tray. With a configured board and XButton 2, open Pixel in the desktop Lab to check the center and boundary of the detection zone.",
          "После тайм-аута платы можно возобновить сеанс из окна или трея. В настольном Silune Lab появилась вкладка «Пиксель» для проверки центра и границы зоны с платой и XButton 2."]],
      [["Silune 0.7.0 · Build 7.0.0", "Silune 0.7.0 · Сборка 7.0.0"],
         ["Run a 15-second mouse test from Overview, compare results in Lab 2.0 and inspect backups before restoring. This desktop edition works with an already configured board.",
          "Запустите проверку мыши за 15 секунд с обзора, сравните результаты в Lab 2.0 и проверьте состав копий до восстановления. Настольная версия работает с уже настроенной платой."]],
      [["Silune 0.6.0 · Build 6.0.0", "Silune 0.6.0 · Сборка 6.0.0"],
       ["Test your mouse and display in Silune Lab, compare reports and pick a compact widget size. The Windows app now runs as Silune.exe. Existing profiles stay in their original folder.",
        "В Silune Lab можно проверить мышь и экран и сравнить отчёты. В настройках выбираются язык и размер виджета. Программа теперь запускается через Silune.exe. Профили остались в прежней папке."]],
      [["Silune 0.5.0 · Build 5.0.0", "Silune 0.5.0 · Сборка 5.0.0"],
       ["The editor gained eight sections, profile drafts, a compact view and a one-time connection check for Arduino Leonardo.",
        "В редакторе появились восемь разделов, черновики профилей, компактный режим и разовая проверка подключения Arduino Leonardo."]],
      [["Pupue 0.4.0 · Build 4.0.0", "Pupue 0.4.0 · Сборка 4.0.0"],
       ["This earlier release is the starting point for the tested MSI upgrade to 5.0.0. Keep a backup if you need to return to it.",
        "С этой версии проверен переход на 5.0.0 через MSI. Для возврата сохраните резервную копию профиля."]],
    ],
    links: [
      [["Get Silune " + edition, "Скачать Silune " + edition], publicRelease],
      [["Watch the 0.5.0 tour", "Видео версии 0.5.0"], repo + "/releases/download/v0.5.0/silune.mp4"],
      [["See all releases", "Все выпуски"], repo + "/releases"],
      [["Read the changelog", "История изменений"], source("CHANGELOG.md")],
    ],
  },
  roadmap: {
    title: ["Road to Silune 1.0.0", "Планы на Silune 1.0.0"],
    intro: studio ? [
      "The Windows recorder is built in Rust. See the release notes for available features and the roadmap for the remaining work.",
      "Движок записи под Windows написан на Rust. В истории выпусков перечислены готовые функции, а в плане — следующие этапы.",
    ] : [
      "We plan to build a recording and streaming studio in Rust for Windows. The 0.7.3 pre-release does not include these features.",
      "К версии 1.0.0 планируем добавить студию записи и трансляций на Rust для Windows. В предварительном выпуске 0.7.3 этих функций пока нет.",
    ],
    rows: [
      [["Clips and recording", "Клипы и запись"],
       ["A hotkey will save the last few seconds of play. We also plan to support full sessions and a local library for trimming and exporting clips.",
        "Горячая клавиша позволит сохранить последние секунды игры. Планируем добавить запись всего сеанса и локальную библиотеку с обрезкой и экспортом клипов."]],
      [["Scenes and sound", "Сцены и звук"],
       ["Scenes will combine a game, a window or a display with a camera. A mixer will control the microphone and application audio separately.",
        "В одной сцене можно будет совместить игру, окно или экран с изображением камеры. Микшер позволит раздельно регулировать громкость микрофона и приложений."]],
      [["Live streaming", "Прямые трансляции"],
       ["We plan to support scene previews, switching scenes on air and monitoring the connection during a stream.",
        "В планах — предпросмотр перед эфиром, смена сцен во время трансляции и контроль качества соединения."]],
      [["Memory and performance", "Память и производительность"],
       ["Limit the replay buffer and measure memory, dropped frames and audio sync while idle, recording and streaming.",
        "Ограничим размер буфера повторов и измерим расход памяти в простое, при записи и в эфире. Проверим пропуски кадров и синхронизацию звука."]],
    ],
    links: [
      [["Read the 1.0.0 plan", "Полный план 1.0.0"], source("docs/SILUNE-1.0.md")],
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
      ...(studio ? [
        [["Your recordings", "Ваши записи"],
         ["Studio writes MP4 files to the folder you choose. Recording requires an explicit source. Check the audio selection before starting. System audio can include calls and notification sounds.",
          "Studio сохраняет MP4 в выбранной папке. Для записи нужно выбрать источник. Перед стартом проверьте настройки аудио. В системный звук могут попасть звонки и уведомления."]],
      ] : []),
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
       archiveTag ? [
         "Run this command in the same folder. The attestation for the " + edition + " archive records the original build tag v" + version + ". Keep it in the command.",
         "Выполните команду в той же папке. В сведениях о сборке архива " + edition + " указан исходный тег v" + version + ". Оставьте его в команде.",
       ] : ["Run this GitHub CLI command in the same folder to check the MSI against the Silune release workflow.",
        "В той же папке выполните команду GitHub CLI, чтобы убедиться, что MSI собран процессом выпуска Silune."],
       "gh attestation verify .\\" + files.msi.name + " --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v" + version],
      [["Archive 0.5.0 · Build 5.0.0", "Архив 0.5.0 · Сборка 5.0.0"],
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
