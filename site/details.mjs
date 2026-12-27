import { source, repo, hardwareReport, publicRelease } from "./catalog.mjs";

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
      [["Open Silune 6.0", "Открыть Silune 6.0"],
       ["The local candidate appears as Silune in Start. To run the editor offline, quit the tray session and run this command in the folder containing Silune.exe.",
        "Локальный кандидат появится в меню «Пуск» под именем Silune. Для автономного запуска завершите сеанс в трее и выполните команду в папке с Silune.exe."],
       ".\\Silune.exe --silune"],
      [["Open the 5.0 editor", "Открыть редактор 5.0"],
       ["Extract the Windows ZIP into its own folder. In that folder, open PowerShell and run the command below.",
        "Распакуйте ZIP для Windows в отдельную папку, откройте в ней PowerShell и выполните команду ниже."],
       ".\\pupue.exe --silune"],
      [["Read board status", "Проверить подключение"],
       ["In the 5.0 editor, choose Подключение → Проверить подключение for a one-time firmware and mouse check. The probe leaves the session off.",
        "В редакторе 5.0 выберите «Подключение → Проверить подключение». Это разовая проверка прошивки и мыши. Рабочий сеанс останется выключенным."]],
      [["Save a profile", "Сохранить профиль"],
       ["Select a setting and choose Применить to save it. Use Профили to compare revisions or import selected settings.",
        "Измените настройку и нажмите «Применить». В разделе «Профили» можно сравнить ревизии или импортировать выбранные параметры."]],
      [["Upgrade from 4.x", "Обновить версию 4.x"],
       ["Quit the previous release from its tray menu. Back up the entire profile folder and keep the previous installer until you check the new version.",
        "Завершите работу старой версии через трей. Скопируйте папку профиля целиком. Сохраните предыдущий установщик до проверки новой версии."],
       "%LOCALAPPDATA%\\Pupue"],
    ],
    links: [
      [["Silune 6 guide", "Руководство Silune 6"], source("docs/SILUNE-6.md")],
      [["5.0 guide", "Руководство 5.0"], [repo + "/blob/v5.0.0/README.en.md", source("docs/GUIDE.ru.md")]],
      [["See CLI commands", "Команды CLI"], [source("docs/CLI.en.md"), source("docs/CLI.ru.md")]],
      [["Get support", "Поддержка"], source("SUPPORT.md")],
    ],
  },
  changelog: {
    title: ["Windows releases", "Выпуски для Windows"],
    intro: [
      "Compare published versions and check which changes are still under development. The latest stable build is listed on GitHub.",
      "Сравните выпущенные версии и узнайте, что ещё в разработке. Последняя стабильная сборка доступна на GitHub.",
    ],
    rows: [
      [["Silune 6.0 · development", "Silune 6.0 · в разработке"],
       ["The local candidate adds Silune Lab, a model viewer, compact widgets and a language picker. You can try the browser input test here.",
        "В локальном кандидате появились Silune Lab, просмотр моделей, виджеты и выбор языка. Проверку ввода можно попробовать прямо в браузере."]],
      [["Silune 5.0.0 · 26 Dec 2026", "Silune 5.0.0 · 26 декабря 2026"],
       ["The editor gained eight sections, profile drafts, a compact view and a one-time connection check for Arduino Leonardo.",
        "В редакторе появились восемь разделов, черновики профилей, компактный режим и разовая проверка подключения Arduino Leonardo."]],
      [["Pupue 4.0.0", "Pupue 4.0.0"],
       ["This earlier release is the starting point for the tested MSI upgrade to 5.0.0. Keep a backup if you need to return to it.",
        "С этой версии проверен переход на 5.0.0 через MSI. Для возврата сохраните резервную копию профиля."]],
    ],
    links: [
      [["See all releases", "Все выпуски"], repo + "/releases"],
      [["Read the changelog", "История изменений"], source("CHANGELOG.md")],
    ],
  },
  roadmap: {
    title: ["Plans for Silune 6", "Планы для Silune 6"],
    intro: [
      "The following items describe development goals. Check the release notes for the features in your installer.",
      "Здесь перечислены цели разработки. Возможности конкретного установщика указаны в описании выпуска.",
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
    intro: [
      "The 5.0.0 Windows files do not carry an Authenticode publisher signature. GitHub provides checksums and a build provenance record.",
      "У файлов Windows версии 5.0.0 нет подписи издателя Authenticode. На GitHub доступны контрольные суммы и сведения о происхождении сборки.",
    ],
    rows: [
      [["Compare the SHA-256 digest", "Сверить SHA-256"],
       ["Download the MSI and its matching .sha256 file from the same release. Compare the output below to the digest in that file. Stop if they differ.",
        "Скачайте MSI и файл .sha256 из одного выпуска. Сравните результат команды со значением из файла. Если они различаются, остановите установку."],
       "Get-FileHash .\\pupue-5.0.0-windows-x64.msi -Algorithm SHA256"],
      [["Check where the EXE came from", "Уточнить происхождение EXE"],
       ["Run this GitHub CLI command in the folder containing the standalone 5.0.0 EXE. The build certificate records the original repository name, kyomi-ml/Pupue. Keep that name and the exact workflow revision in the command.",
        "Выполните команду GitHub CLI в папке с отдельным EXE версии 5.0.0. В сертификате сборки записано прежнее имя репозитория kyomi-ml/Pupue. Оставьте в команде это имя и точную ревизию сборки."],
       "gh attestation verify .\\pupue.exe --owner kyomi-ml --signer-workflow kyomi-ml/Pupue/.github/workflows/release.yml --source-digest 62851746815e8c15e58ad79496b2c399a93e0837"],
      [["Report a vulnerability privately", "Сообщить об уязвимости приватно"],
       ["Use GitHub's private security form. Omit keys, profiles, device serials and personal paths.",
        "Воспользуйтесь приватной формой GitHub. Исключите ключи, профили, серийные номера и личные пути."]],
    ],
    links: [
      [["Report privately", "Сообщить приватно"], repo + "/security/advisories/new"],
      [["Read the security policy", "Политика безопасности"], source("SECURITY.md")],
    ],
  },
};

export const resources = {
  report: source(hardwareReport),
  release: publicRelease,
};
