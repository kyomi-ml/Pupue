import { source, repo, hardwareReport } from "./catalog.mjs";
import release from "./release.json" with { type: "json" };

// GitHub uses the archive tag. Windows, signed files and attestations retain
// the original version. A fresh stable sync has no archiveTag.
const { version, files, authenticode, archiveTag } = release;
const studio = !archiveTag;
export const stable = studio && release.channel === "stable";
const update101 = stable && version !== "1.0.0";
export const introduced = (minor, patch) => {
  const [a, b, c] = version.split(".").map(Number);
  return studio && (a > 0 || b > minor || (b === minor && c >= patch));
};
const tag = archiveTag ?? "v" + version;
export const edition = tag.slice(1);
const download = repo + "/releases/download/" + tag + "/";
const publicRelease = repo + "/releases/tag/" + tag;

// Show the recording workflow only when the corresponding MSI is public.
export const liveTools = [
  ["scenes", ["Build a scene", "Соберите сцену"],
    ["Layer your game, camera and captions. Preview the next scene in a draft, then switch with a cut, fade or slide.",
     "Добавьте окно игры, камеру и подпись. Проверьте следующую сцену в черновике и переключитесь на неё сразу, с затуханием или сдвигом."]],
  ["stream", ["Go live", "Выйдите в эфир"],
    ["Check the destination and mix before you start. Twitch and YouTube presets fill in the server address. RTMP, RTMPS and SRT were tested on local servers only.",
     "Проверьте адрес и общий микс перед началом эфира. Профили Twitch и YouTube подставят адрес сервера. RTMP, RTMPS и SRT проверены только на локальных серверах."]],
  ["camera", ["Experimental virtual camera", "Экспериментальная виртуальная камера"],
    ["Experimental in " + edition + ". Windows Server blocked the camera session (0x80070005). Delivery to calling apps is unverified. On Windows 11, open Recording → Virtual camera. Installing the optional component needs administrator approval (UAC). Start the camera in Silune, then select Silune in your calling app.",
     "Экспериментальная функция " + edition + ". Windows Server отклонила запуск сеанса (0x80070005). Передача видео в приложения для звонков не подтверждена. В Windows 11 откройте «Запись → Виртуальная камера». Установку компонента нужно отдельно подтвердить в окне UAC. Запустите камеру в Silune и выберите её в приложении для звонков."]],
];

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
        ...(introduced(8, 6) ? [
          [["Edit a clip", "Смонтировать клип"],
           ["Open a video in Clips and choose Edit. Split the timeline, remove unwanted sections and choose a format. Export MP4 saves a new file and keeps your original.",
            "Откройте клип и выберите «Монтаж». Разделите запись, уберите лишние фрагменты и выберите формат кадра. «Экспорт MP4» сохранит новый файл. Исходник останется на месте."]],
        ] : []),
        ...(introduced(8, 5) ? [
          [["Record a game automatically", "Записывать игру автоматически"],
           ["Select the game window, open App rules and set a focus delay. Enable automatic recording and choose separately whether to include the app’s audio.",
            "Выберите окно игры, откройте «Правила приложений» и задайте задержку после переключения на игру. Включите автозапись и отдельно разрешите захват звука игры."]],
        ] : []),
        ...(update101 ? [
        [["Display capture and replay", "Экран и повторы"],
         ["Choose Auto for an unrotated SDR display with pointer capture off to try DXGI first. For a window, Windows may keep the border. Remember one display and enable automatic replay only if it is safe to capture from launch.",
          "Для одного неповёрнутого SDR-экрана без курсора выберите «Авто», чтобы сначала попробовать DXGI. Для окна Windows может сохранить рамку. Включайте автоматический буфер только для экрана, который можно записывать сразу после запуска."]],
        [["Share a smaller file", "Как уменьшить клип"],
         ["Open a clip and set a size limit in Compact MP4. Copy the file with its first audio track, then paste it into your chat. Check the mix before sending.",
          "Откройте клип и задайте лимит в разделе «Компактный MP4». Скопируйте файл с первой звуковой дорожкой и вставьте в чат. Перед отправкой проверьте микс."]],
      ] : []),
      ...(stable ? liveTools.map(([, title, body]) => [title, body]) : []),
        ...(introduced(8, 4) ? [
          [["Watch a recent clip", "Посмотреть недавний клип"],
           ["Open Clips, select a video and press Play. The player starts muted. Use Add to index a local folder. Files stay where they are.",
            "В «Клипах» выберите видео и нажмите «Воспроизвести». Звук вначале выключен. Для импорта локальной папки нажмите «Добавить». Файлы останутся на месте."]],
          [["Test your GPU", "Проверить видеокарту"],
           ["Choose your NVIDIA or AMD adapter in Recording and run the GPU test in Silune Lab. If the hardware encoder is unavailable, try automatic selection or CPU.",
            "В разделе «Запись» выберите видеокарту NVIDIA или AMD и проверьте её в Silune Lab. Если аппаратный кодировщик недоступен, попробуйте автоматический выбор или CPU."]],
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
         ["Select an app and the rest of the system, then add a microphone if needed. Silune automatically saves a mix for playback and separate tracks for editing.",
          "Разделите звук приложения и остальной системы. При необходимости добавьте микрофон. Silune автоматически сохранит общий микс для просмотра и отдельные дорожки для монтажа."]],
      ] : []),
      [["Open Silune " + edition, "Открыть Silune " + edition],
       ["The MSI adds Silune to Start. To run the editor offline, quit the tray session and run this command in the folder containing Silune.exe.",
        "Установщик добавит Silune в меню «Пуск». Для автономного запуска завершите сеанс в трее и выполните команду в папке с Silune.exe."],
       ".\\Silune.exe --silune"],
      [["Open the 5.0 editor", "Открыть редактор 5.0"],
       ["Extract the Windows ZIP into its own folder. In that folder, open PowerShell and run the command below.",
        "Распакуйте ZIP для Windows в отдельную папку, откройте в ней PowerShell и выполните команду ниже."],
       ".\\pupue.exe --silune"],
      ...(!studio ? [[["Read board status", "Проверить подключение"],
       ["In the offline editor, open the connection menu to check the firmware and mouse once. This leaves the working session off.",
        "В автономном редакторе выберите «Подключение → Проверить подключение». Это разовая проверка прошивки и мыши. Рабочий сеанс останется выключенным."]]] : []),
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
      ...(update101 ? [[["Replay, games and compact files", "Повторы, игры и компактные файлы"], source("docs/STUDIO-1.0.1.md")]] : []),
      ...(stable ? [[["Import from OBS and local WebSocket control", "Импорт из OBS и локальное управление через WebSocket"], source("docs/STUDIO-INTEROP.md")]] : []),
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
      ...(stable ? [
        ...(update101 ? [
          [["Silune 1.0.1 · Game replay and compact clips", "Silune 1.0.1 · Игровые повторы и компактные клипы"],
           ["Remember a display, create rules for Steam and Epic games and save a replay from the tray. Check audio interruptions in the mixer. Copy a size-limited MP4 or extract all AAC tracks to M4A.",
            "Запомните дисплей, настройте правила для игр Steam и Epic и сохраняйте повтор из трея. Следите за обрывами звука в микшере. Скопируйте MP4 с лимитом размера или извлеките все дорожки AAC в M4A."]],
        ] : []),
        [["Silune 1.0.0 · Scenes and live streaming", "Silune 1.0.0 · Сцены и прямые эфиры"],
         ["Build scenes, apply layer filters and lower game audio while speaking. Stream to RTMP, RTMPS or SRT. Import supported OBS settings. The Windows 11 virtual camera is experimental. Video delivery to calling apps remains unverified.",
          "Собирайте сцены, применяйте фильтры к слоям и приглушайте игру во время речи. Ведите эфир по RTMP, RTMPS или SRT. Переносите поддерживаемые настройки OBS. Виртуальная камера Windows 11 пока экспериментальная. Передача видео в приложения для звонков не подтверждена."]],
      ] : []),
      ...(introduced(8, 6) ? [
        [["Silune 0.8.6 · Clip editor", "Silune 0.8.6 · Монтаж клипов"],
         ["Trim and combine clips, add subtitles and adjust audio in the main window. Export a separate landscape, portrait or square MP4.",
          "Обрезайте и соединяйте клипы, добавляйте субтитры и настраивайте звук в главном окне. Экспортируйте отдельный MP4 в горизонтальном, вертикальном или квадратном формате."]],
      ] : []),
      ...(introduced(8, 5) ? [
        [["Silune 0.8.5 · App rules and highlights", "Silune 0.8.5 · Правила приложений и моменты"],
         ["Start recording when a selected game comes into focus. Mark a moment to save a replay and add a camera overlay to manual recordings.",
          "Запускайте запись при переходе в выбранную игру. Сохраняйте повторы по меткам и добавляйте изображение с камеры при ручном запуске записи."]],
      ] : []),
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
    title: stable ? ["After Silune 1.0.0", "После Silune 1.0.0"] : ["Road to Silune 1.0.0", "Планы на Silune 1.0.0"],
    intro: stable ? [
      "Silune 1.0.0 brings scenes and live streaming to the Rust recorder for Windows. These are the areas we want to explore next.",
      "В Silune 1.0.0 к записи экрана на Rust добавились сцены и прямые эфиры. Дальше планируем проверить больше сценариев.",
    ] : introduced(8, 6) ? [
      "The current download is Silune " + edition + ". It records, replays and edits clips in one Rust window. The 1.0.0 demo also shows tools still in development.",
      "Сейчас для загрузки доступна Silune " + edition + ". Запись, повторы и монтаж работают в одном окне на Rust. В демо 1.0.0 также показаны функции в разработке.",
    ] : studio ? [
      "The Windows recorder is built in Rust. This plan covers work beyond Silune " + edition + ".",
      "Движок записи для Windows написан на Rust. Здесь собраны планы после Silune " + edition + ".",
    ] : [
      "We plan to build a recording and streaming studio in Rust for Windows. The 0.7.3 pre-release does not include these features.",
      "К версии 1.0.0 планируем добавить студию записи и трансляций на Rust для Windows. В предварительном выпуске 0.7.3 этих функций пока нет.",
    ],
    rows: [
      ...(!stable ? [
        [["Scenes and sound", "Сцены и звук"],
         ["The 1.0.0 plan includes a draft scene, transitions, filters and a mixer that can lower game audio while you speak.",
          "В план 1.0.0 входят черновик сцены, переходы, фильтры и автоматическое приглушение игры во время речи."]],
        [["Live streaming", "Прямые эфиры"],
         ["We’re preparing presets for Twitch and YouTube. Protocol checks cover RTMP, RTMPS and SRT on local servers only.",
          "Готовим профили Twitch и YouTube. Протоколы RTMP, RTMPS и SRT проверены только на локальных серверах."]],
        [["Optional virtual camera", "Виртуальная камера по желанию"],
         ["We’re preparing a Windows 11 component for sending a scene to a video call. It will require a separate administrator confirmation.",
          "Готовим компонент для передачи сцены в видеозвонок в Windows 11. Его установку нужно будет отдельно подтвердить от имени администратора."]],
      ] : [
        [["Live service checks", "Проверка сервисов трансляций"],
         ["Tests covered RTMP, RTMPS and SRT on local servers. Broadcasts to Twitch and YouTube accounts remain untested.",
          "RTMP, RTMPS и SRT проверены на локальных серверах. Эфиры на аккаунтах Twitch и YouTube пока не проверялись."]],
      ]),
      [["Hardware and memory", "Видеокарты и память"],
       ["We want to compare memory use, dropped frames and audio sync across more NVIDIA and AMD configurations.",
        "Планируем сравнить расход памяти, пропуски кадров и синхронизацию звука на разных конфигурациях NVIDIA и AMD."]],
      [["Sharing clips", "Обмен клипами"],
       ["Cloud uploads, accounts and a social feed are outside the scope of 1.0.0. Local recording works offline.",
        "Облачные загрузки, аккаунты и ленту отложили до следующих версий. Локальная запись работает без интернета."]],
    ],
    links: [
      [stable ? ["1.0.0 scope", "Состав 1.0.0"] : ["Read the 1.0.0 plan", "Полный план 1.0.0"], source("docs/SILUNE-1.0.md")],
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
         ["Silune saves MP4 files locally. Before sharing a file, check every audio track. A separate track may still contain a call you muted in the mix.",
          "Silune сохраняет MP4 локально. Перед отправкой файла проверьте все звуковые дорожки. Разговор может остаться на отдельной дорожке, даже если его нет в общем миксе."]],
      ] : []),
      ...(stable ? [
        [["Streaming", "Трансляции"],
         ["Review the destination and mix before going live. Individual audio tracks stay local. The connection keeps credentials in memory for retries until the stream ends. Plain RTMP and SRT without a passphrase are unencrypted.",
          "До начала эфира проверьте адрес и общий микс. Отдельные дорожки остаются на компьютере. До конца эфира данные подключения хранятся в памяти для повторного соединения. Обычный RTMP и SRT без пароля передают данные без шифрования."]],
        [["Experimental virtual camera", "Экспериментальная виртуальная камера"],
         ["Installing Silune Camera does not start sharing. After you start it, apps with camera access in your Windows session may receive the video. Stop the camera in Silune when you finish.",
          "Установка Silune Camera сама по себе не запускает передачу. После запуска камеры видео могут получить приложения с доступом к камере в вашем сеансе Windows. По завершении остановите камеру в Silune."]],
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
