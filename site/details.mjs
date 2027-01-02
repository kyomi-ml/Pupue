import { source, repo, hardwareReport, verificationSource } from "./catalog.mjs";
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

// Activate version-specific directions only after the signed download changes.
export const update102 = update101 && version !== "1.0.1";
export const update103 = update102 && version !== "1.0.2";
const update104 = update103 && version !== "1.0.3";
const update105 = update104 && version !== "1.0.4";
export const recordingGuide = source(update102 ? "docs/STUDIO-" + version + ".md" : "docs/STUDIO.md");

// Copy and links are translated together. Claims attached to a specific build
// stay versioned even when GitHub's latest release changes.
export const information = {
  docs: {
    title: ["Your first recording", "Первая запись"],
    intro: update102 ? [
      "Open Silune from Start. Choose a window in Recording, find your videos in Clips and set up shortcuts in Settings.",
      "Откройте Silune через «Пуск». В «Записи» выберите окно, в «Клипах» найдите готовое видео, а в «Настройках» назначьте горячие клавиши.",
    ] : [
      "Open Silune from Start. Choose what to capture and check which audio sources you want to include.",
      "Откройте Silune через «Пуск». Выберите, что хотите записать, и проверьте, какой звук попадёт в видео.",
    ],
    rows: [
      ...(studio ? [
        [["Record a window", "Записать окно"],
         ["Choose a source and select the game window. Check Audio and Microphone, then press Start recording. Stop the recording to save an MP4 on your PC.",
          "Нажмите «Выбрать источник» и укажите окно игры. Проверьте источник звука и микрофон, затем нажмите «Начать запись». После остановки Silune сохранит MP4 на компьютере."],
          ...(introduced(8, 1) ? [] : [".\\Silune.exe --studio"])],
        ...(introduced(8, 2) ? [
          [["Save a replay", "Сохранить повтор"],
           update105 ? [
             "Turn on Replay in RAM under Instant replay. Choose 120 seconds and leave Also save the full session off for clips only. Click Apply and start the buffer once. After a highlight, click Save replay or use your shortcut.",
             "В «Мгновенном повторе» включите «Буфер в ОЗУ» и выберите 120 секунд. Для одних клипов оставьте «Также сохранять весь сеанс» выключенным. Нажмите «Применить» и один раз запустите буфер. После удачного момента нажмите «Сохранить повтор» или используйте свою горячую клавишу.",
           ] : ["In Instant replay, turn on Keep recent footage, choose a duration and press Apply. Start the buffer before you play. Press Save replay after a good moment. If you only run the buffer, unsaved footage disappears when you stop.",
            "В «Мгновенном повторе» включите «Хранить последние кадры», задайте длительность и нажмите «Применить». Запустите буфер до начала игры. После удачного момента нажмите «Сохранить повтор». Если включён только буфер, при остановке останутся лишь сохранённые клипы."]],
        ] : []),
        ...(update104 ? [
          [["Save another replay without restarting", "Как сохранить ещё один повтор"],
           update105 ? [
             "At 02:00 the buffer keeps rolling. Each save writes a separate clip and its metadata. Low memory can shorten the available history. Check the counter before saving. In Settings → Personalisation you can hide the notification or set its sound to 0%.",
             "На отметке 02:00 буфер продолжает работать. Каждое сохранение создаёт отдельный клип и файл меток. При нехватке памяти доступная история может стать короче. Проверяйте счётчик перед сохранением. В разделе «Настройки → Персонализация» можно скрыть уведомление или установить громкость на 0%.",
           ] : ["A new SSD buffer keeps the last two minutes. When the readout reaches 02:00, new frames replace the oldest ones. Use your shortcut again for a separate clip. Settings → Personalisation lets you turn off the save notification or set its sound to 0%.",
            "Новый буфер на SSD хранит последние две минуты. Когда счётчик дойдёт до 02:00, новые кадры продолжат заменять старые. Снова нажмите назначенную клавишу или удерживайте её, чтобы сохранить отдельный клип. В разделе «Настройки → Персонализация» можно отключить уведомления или установить громкость сигнала на 0%."]],
          [["Use the Windows tray menu", "Меню в трее Windows"],
           ["Right-click the Silune icon in the notification area. Use the arrow keys to select a command, Enter to run it and Esc to dismiss the menu. While the replay buffer is running, you can save a replay here.",
            "Щёлкните правой кнопкой мыши по значку Silune в области уведомлений. Выберите команду стрелками и нажмите Enter. Чтобы закрыть меню, нажмите Esc. Если запущен буфер повтора, здесь можно сохранить клип."]],
        ] : []),
        ...(update103 ? [
          [["Watch a recording", "Посмотреть запись"],
           ["Open Clips and select a thumbnail. Playback starts muted. Click Unmute below the video to hear the recording. Use Add to include a local folder.",
            "Откройте «Клипы» и нажмите на миниатюру. Видео запустится без звука. Под видео нажмите «Включить звук». Для импорта локальной папки выберите «Добавить»."]],
          [["Remove a clip and keep the file", "Убрать клип и сохранить файл"],
           ["Choose Remove from library on the clip card. Silune keeps the file in its original folder. To bring the clip back, open Clips → Trash → Restore.",
            "Нажмите «Убрать из библиотеки» на карточке клипа. Файл останется в исходной папке. Чтобы вернуть клип, выберите «Клипы → Корзина → Восстановить»."]],
          [["Check a black thumbnail", "Проверить чёрную миниатюру"],
           ["If a video starts on black, Silune looks for a later frame near the start. A long fade can still leave the thumbnail black. Seek to the middle of the clip and check the original file in another player if needed.",
            "Если первый кадр чёрный, Silune попробует найти изображение чуть дальше. При долгом затемнении миниатюра может остаться чёрной. Переместите ползунок к середине клипа. Если изображения нет, проверьте исходный файл в другом проигрывателе."]],
        ] : introduced(8, 4) ? [
          [["Find a recording", "Найти запись"],
           ["Open Clips, select a video and press Play. The player starts muted. Use Add to include a local folder. Your files stay where they are.",
            "В «Клипах» выберите видео и нажмите «Воспроизвести». Звук вначале выключен. Для импорта локальной папки нажмите «Добавить». Файлы останутся на месте."]],
        ] : []),
        ...(introduced(8, 6) ? [
          [["Edit a clip", "Смонтировать клип"],
           ["Open a video in Clips and choose Edit. Split the timeline, remove unwanted sections and choose a format. Export MP4 saves a new file and keeps your original.",
            "Откройте клип и выберите «Монтаж». Разделите запись, уберите лишние фрагменты и выберите формат кадра. «Экспорт MP4» сохранит новый файл. Исходник останется на месте."]],
        ] : []),
        ...(update101 ? [
          [["Share a smaller file", "Уменьшить клип для чата"],
           ["Set a size limit in Compact MP4. Only the first audio track goes into this copy. Play it once to check the sound before pasting it into a chat.",
            "Задайте лимит размера в разделе «Компактный MP4». В копию попадёт только первая звуковая дорожка. Перед отправкой в чат проверьте звук в готовом файле."]],
        ] : []),
        [["Separate audio tracks", "Разделить звук"],
         ["Select a window, then choose App and other audio. Switch on the microphone if you want to include your voice. Silune saves a mix for playback and separate tracks for editing.",
          "Выберите окно и вариант «Приложение и остальной звук». Если нужен ваш голос, включите микрофон. Silune сохранит общий звук для просмотра и отдельные дорожки для монтажа."]],
        ...(update102 ? [
          [["Set a shortcut", "Назначить клавишу"],
           ["Open Settings → Shortcuts. Assign a short replay to a press and a longer one to a hold. Set the hold time, then apply your changes.",
            "Откройте «Настройки → Горячие клавиши». Назначьте на нажатие короткий повтор, а на удержание длинный. Задайте время удержания и примените изменения."]],
          [["Record a game automatically", "Записывать игру автоматически"],
           ["Open Settings → App rules. Choose your game, check its executable and choose which action to start when the game is in focus.",
            "Откройте «Настройки → Правила приложений». Выберите игру, проверьте её исполняемый файл и укажите, что запускать при переходе в игру."]],
          [["Display capture", "Записать экран"],
           ["Choose Display · Auto to capture a monitor. On an unrotated SDR display with pointer capture off, Silune tries DXGI first. Open Advanced to choose DXGI or WGC manually. Windows may keep the border around a captured window.",
            "Выберите «Экран · Авто». Для неповёрнутого SDR-экрана без захвата курсора Silune сначала попробует DXGI. В разделе «Дополнительно» можно вручную выбрать DXGI или WGC. При записи окна Windows может сохранить рамку."]],
        ] : update101 ? [
          [["Display capture", "Записать экран"],
           ["Choose Display · Auto for an unrotated SDR display with pointer capture off to try DXGI first. Windows may keep the border around a captured window.",
            "Для неповёрнутого SDR-экрана без захвата курсора выберите «Экран · Авто», чтобы сначала попробовать DXGI. При записи окна Windows может сохранить рамку."]],
        ] : []),
        ...(introduced(8, 4) ? [
          [["Choose a quality preset", "Выбрать качество"],
           ["Open Quality and try 1080p at 60 FPS. Hardware encoding depends on your NVIDIA or AMD adapter, its driver and the codec you choose.",
            "Откройте «Качество» и попробуйте 1080p при 60 FPS. Доступность аппаратного кодирования зависит от модели NVIDIA или AMD, драйвера и выбранного кодека."]],
        ] : []),
      ] : [
        [["Read board status", "Проверить подключение"],
         ["In the offline editor, open the connection menu to check the firmware and mouse once. This leaves the working session off.",
          "В автономном редакторе выберите «Подключение → Проверить подключение». Это разовая проверка прошивки и мыши. Рабочий сеанс останется выключенным."]],
      ]),
      [["Upgrade Silune", "Обновить Silune"],
       ["Finish your recording and quit Silune from the tray. Back up the entire profile folder and keep the previous installer for rollback. Run the new MSI, then open Silune from Start.",
        "Завершите запись и закройте Silune через трей. Скопируйте папку профиля целиком и сохраните прежний установщик для возврата к предыдущей версии. Запустите новый MSI, затем откройте Silune через «Пуск»."],
       "%LOCALAPPDATA%\\Pupue"],
    ],
    links: [
      ...(studio ? [[["Recording guide", "Руководство по записи"], update103 ? [recordingGuide + "#en", recordingGuide + "#ru"] : recordingGuide]] : []),
      ...(update101 && !update102 ? [[["Replay, games and compact files", "Повторы, игры и компактные файлы"], source("docs/STUDIO-1.0.1.md")]] : []),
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
        ...(update105 ? [
          [["Silune 1.0.5 · Replay in RAM", "Silune 1.0.5 · Повтор в ОЗУ"],
           ["The rolling buffer keeps compressed video and sound in memory. Upgrades keep your duration and shortcuts. Start the buffer once, then use the shortcut shown in the main window whenever you want a clip.",
            "Буфер хранит сжатое видео и звук в оперативной памяти. После обновления сохранятся длительность и горячие клавиши. Запустите буфер один раз и сохраняйте клипы сочетанием клавиш из главного окна."]],
        ] : []),
        ...(update104 ? [
          [["Silune 1.0.4 · Instant replay", "Silune 1.0.4 · Мгновенный повтор"],
           ["The rolling buffer shows the available clip length. New buffers default to two minutes on SSD. Saving during a pause uses the last complete video segment. A short notification and a quiet sound confirm a successful save.",
            "Буфер показывает длительность доступного клипа. Для нового буфера предложены две минуты на SSD. На паузе Silune сохраняет повтор до последнего готового фрагмента. Короткое уведомление и тихий звук подтверждают успешное сохранение."]],
          [["Windows tray menu", "Меню в трее Windows"],
           ["The tray now uses a standard Windows context menu with dark mode support. The glass rows and decorative arrow are gone. Keyboard navigation and translated commands remain available. With high contrast enabled or dark menu support unavailable, Windows supplies the system colors.",
            "В трее теперь открывается стандартное контекстное меню Windows с поддержкой тёмной темы. Убраны стеклянные строки и декоративная стрелка. Сохранились управление с клавиатуры и переводы команд. Если включена высокая контрастность или тёмная тема меню недоступна, используются системные цвета."]],
        ] : []),
        ...(update103 ? [
          [["Silune 1.0.3 · Playback and clip management", "Silune 1.0.3 · Просмотр и порядок в библиотеке"],
           ["Clips start muted when opened. Silune looks past a black opening frame when choosing a thumbnail. Remove from library keeps the original file. Restore it from Trash. Cards and controls share a consistent layout. Connection checks now show the result immediately.",
            "Открытый клип сразу воспроизводится без звука. Если первый кадр чёрный, Silune ищет следующий подходящий кадр для миниатюры. «Убрать из библиотеки» сохраняет исходный файл. Вернуть клип можно из корзины. Карточки и кнопки оформлены в одном стиле. Результат проверки подключения виден сразу."]],
        ] : []),
        ...(update102 ? [
          [["Silune 1.0.2 · A simpler recorder", "Silune 1.0.2 · Быстрый доступ к записи"],
           ["Recording, Clips and Settings share one window. Shortcuts and app rules are in Settings. Open Advanced for manual capture and encoding options. The interface no longer includes scenes, streaming, remote control or the virtual camera.",
            "В окне остались «Запись», «Клипы» и «Настройки». Горячие клавиши и правила приложений находятся в настройках. Ручные параметры захвата и кодирования собраны в разделе «Дополнительно». Из интерфейса убрали сцены, эфиры, удалённое управление и виртуальную камеру."]],
        ] : []),
        ...(update101 ? [
          [["Silune 1.0.1 · Game replay and compact clips", "Silune 1.0.1 · Игровые повторы и компактные клипы"],
           ["Remember a display, create rules for Steam and Epic games and save a replay from the tray. Check audio interruptions in the mixer. Copy a size-limited MP4 or extract all AAC tracks to M4A.",
            "Запомните дисплей, настройте правила для игр Steam и Epic и сохраняйте повтор из трея. Следите за обрывами звука в микшере. Скопируйте MP4 с лимитом размера или извлеките все дорожки AAC в M4A."]],
        ] : []),
        [["Silune 1.0.0 · Scenes and live streaming", "Silune 1.0.0 · Сцены и прямые эфиры"],
         ["This version introduced scenes, OBS import and live streaming. RTMP, RTMPS and SRT were checked on local servers only. Windows Server blocked the experimental virtual camera at startup (0x80070005). Video delivery to calling apps remains unverified.",
          "В этой версии появились сцены, импорт из OBS и прямые эфиры. RTMP, RTMPS и SRT проверили только на локальных серверах. Экспериментальная виртуальная камера не запустилась на Windows Server (0x80070005). Передача видео в приложения для звонков не подтверждена."]],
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
          "Из автоматических функций остался цветовой триггер. Убраны наведение и компенсация отдачи. Параметры триггера и сохранённые профили переносятся. Перед обновлением сделайте личную копию для возврата к предыдущей версии."],
         ".\\Silune.exe --silune"],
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
        "В редакторе появились восемь разделов, черновики профилей, компактный режим и разовая проверка подключения Arduino Leonardo."],
       ".\\pupue.exe --silune"],
      [["Pupue 0.4.0 · Build 4.0.0", "Pupue 0.4.0 · Сборка 4.0.0"],
       ["This earlier release is the starting point for the tested MSI upgrade to 5.0.0. Keep a backup if you need to return to it.",
        "С этой версии проверен переход на 5.0.0 через MSI. Для возврата сохраните резервную копию профиля."]],
    ],
    links: [
      [["Get Silune " + edition, "Скачать Silune " + edition], publicRelease],
      [["Silune 7 guide", "Руководство Silune 7"], source("docs/SILUNE-7.md")],
      [["Silune 6 guide", "Руководство Silune 6"], source("docs/SILUNE-6.md")],
      [["0.5.0 archive", "Архив 0.5.0"], [repo + "/blob/v0.5.0/README.en.md", repo + "/blob/v0.5.0/docs/GUIDE.ru.md"]],
      [["Watch the 0.5.0 tour", "Видео версии 0.5.0"], repo + "/releases/download/v0.5.0/silune.mp4"],
      [["See all releases", "Все выпуски"], repo + "/releases"],
      [["Read the changelog", "История изменений"], source("CHANGELOG.md")],
    ],
  },
  roadmap: {
    title: ["Recording tests", "Планы тестирования"],
    intro: [
      "Silune " + edition + " uses a native Rust window. Our next checks focus on how recording affects gameplay and how reliably clips keep their audio.",
      "Silune " + edition + " работает в нативном окне на Rust. Хотим проверить, как запись влияет на игру и насколько точно звук совпадает с изображением в клипах.",
    ],
    rows: [
      [["Longer sessions", "Долгие сеансы"],
       ["We plan to measure memory use, disk writes and repeated frames during long matches with instant replay enabled.",
        "Планируем измерить расход памяти, объём записи на диск и число повторяющихся кадров во время долгих матчей с включённым буфером."]],
      [["Hardware encoding", "Аппаратное кодирование"],
       ["We want to compare more NVIDIA and AMD configurations at different resolutions and frame rates. A short encoding test alone cannot predict performance during gameplay.",
        "Хотим проверить больше видеокарт NVIDIA и AMD при разных разрешениях и частотах кадров. Короткий тест кодирования не показывает, как карта справится с записью во время игры."]],
      [["Audio sync", "Синхронизация звука"],
       ["We plan to check clips after changing audio devices, pausing a recording and saving several replays in a row.",
        "Проверим, как совпадают звук и изображение после смены аудиоустройства, паузы и сохранения нескольких повторов подряд."]],
    ],
    links: [
      ...(update101 ? [[["GPU test results for 1.0.1", "Проверка видеокарт в 1.0.1"], source("docs/engineering/STUDIO-GPU-101.md")]] : []),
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
      ...(update101 ? [
        [["Automatic recording", "Автоматическая запись"],
         ["Display capture can include notifications and other windows. Check the selected display and audio before enabling the replay buffer at startup.",
          "При захвате экрана в видео могут попасть уведомления и другие окна. Проверьте выбранный дисплей и звук, прежде чем запускать буфер вместе с Silune."]],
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
       "gh attestation verify .\\" + files.msi.name + " --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml " + verificationSource(version)],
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
