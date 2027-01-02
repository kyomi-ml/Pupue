<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Запись игр, мгновенные повторы и монтаж клипов для Windows</strong></p>

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v1.0.2/Silune-1.0.2-windows-x64.msi"><strong>Скачать MSI 1.0.2 · Windows x64</strong></a>　·　<a href="README.en.md">English</a></p>

<p align="center"><a href="#первый-запуск">Быстрый старт</a>　·　<a href="docs/STUDIO-1.0.2.md#ru">Руководство</a>　·　<a href="https://kyomi-ml.github.io/Silune/ru/">Сайт</a>　·　<a href="CHANGELOG.md">История версий</a></p>

Запишите весь матч или сохраните последние 30 секунд одной клавишей. Обрежьте клип и подготовьте MP4 для чата в том же окне. **Silune** работает локально, без аккаунта и подключения к интернету.

<p align="center"><a href="docs/STUDIO-1.0.2.md#ru"><img src="media/studio-ru.png" width="832" alt="Главное окно Silune с выбором источника, кнопкой записи, последними клипами и звуком"></a></p>

В **Silune 1.0.2** по умолчанию три вкладки — **Запись**, **Клипы** и **Настройки**. Чтобы быстро найти команду, нажмите <kbd>Ctrl</kbd> + <kbd>K</kbd>. На снимках показаны демонстрационные данные.

<!-- downloads -->
## Скачать MSI 1.0.2

[**Скачайте MSI для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.2/Silune-1.0.2-windows-x64.msi) для установки или обновления Silune. После установки откройте Silune через меню «Пуск».

**Обновляетесь с Pupue?** Сохраните изменения и завершите сеанс через «STOP и выход» в трее. Сделайте приватную копию `%LOCALAPPDATA%\Pupue` и сохраните старый установщик. [Как обновиться и вернуться к прежней версии](#обновление-и-возврат)

<a id="verify"></a>
<details>
<summary>Как проверить загрузку перед запуском</summary>

У MSI нет подписи издателя Authenticode. Откройте PowerShell в папке загрузки и проверьте файл перед запуском.

```powershell
$file = ".\Silune-1.0.2-windows-x64.msi"
$expected = 'acb7f55e5cbeca392644bca8412d700093b3470be6f784344d16f041bc19933a'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Сумма не совпала. Не запускайте файл." }
"SHA-256 совпадает"
```

Проверьте происхождение сборки через GitHub CLI командой `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/heads/master --source-digest d379b8a15d8eaf398a58935549388e72c052f197`. В [репозитории](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v1.0.2) сохранены подписанный манифест сборки, список зависимостей и контрольная сумма MSI.

</details>
<!-- /downloads -->

## Первый запуск

1. На вкладке **Запись** нажмите **Выбрать источник**. Выберите окно игры или дисплей в разделе **Экран · Авто**. Нажмите **Показать кадр** и проверьте, что в запись не попадут личные уведомления.
2. В блоке **Аудио** выберите звук. Если записываете окно игры, выберите **Приложение и остальной звук**, чтобы разделить звук игры и других программ по дорожкам. Микрофон включается отдельно.
3. Нажмите **Начать запись**. Когда закончите, нажмите **Остановить** и дождитесь появления MP4 на вкладке **Клипы**.

## Сохраните нужный момент

Перед игрой откройте **Мгновенный повтор**. Включите **Хранить последние кадры**, выберите 30 секунд и нажмите **Применить**. Если нужны только клипы, оставьте **Сохранять весь сеанс** выключенным.

Нажмите **Запустить буфер**. После удачного момента нажмите **Сохранить повтор**. Счётчик рядом с кнопкой показывает, сколько видео уже накопилось. При остановке буфера несохранённые кадры пропадут.

<p align="center"><img src="media/recording-active-ru.png" width="48%" alt="Идёт запись матча с кнопками паузы и остановки"> <img src="media/recording-replay-ru.png" width="48%" alt="Буфер накопил 30 секунд, доступна кнопка сохранения повтора"></p>

**Короткий и длинный повтор одной клавишей.** Откройте **Настройки → Горячие клавиши**. Добавьте действие **Сохранить клип** дважды с одним и тем же сочетанием. Задайте для нажатия 15 секунд, а для удержания — всю длину буфера с порогом 600 мс.

<details>
<summary>Где выбрать папку, качество или автозапись игры</summary>

| Задача | Путь |
| --- | --- |
| Изменить папку для новых видео | **Настройки → Папка записи** |
| Включать запись при запуске игры | **Настройки → Правила приложений**. Проверьте путь к игре, прежде чем разрешать запись. |
| Выбрать разрешение и частоту кадров | **Запись → Качество**. Начните с 1080p при 60 FPS. |
| Сменить видеокарту, кодек или битрейт | **Качество → Дополнительно** |
| Обрезать кадр, включить захват курсора или выбрать DXGI | **Источник → Дополнительно** |

<p align="center"><img src="media/studio-settings-ru.png" width="720" alt="Настройки папки, горячих клавиш, автозаписи и оформления"></p>

[Как убрать жёлтую рамку и включить буфер при запуске](docs/STUDIO-1.0.2.md#ru)

</details>

## Соберите ролик из клипов

Откройте **Клипы** и найдите запись по названию. Значок ножниц под миниатюрой открывает **Монтаж**. Выберите кадр стрелками ← и →, нажмите **Разделить** и удалите лишнее. **Экспорт MP4** создаст отдельный файл.

<p align="center"><img src="media/clips-ru.png" width="48%" alt="Библиотека клипов с поиском и фильтрами"> <img src="media/studio-editor-ru.png" width="48%" alt="Редактор с кадром видео и шкалой времени"></p>

**Для отправки в чат** нажмите карандаш под клипом и найдите **Компактный MP4**. Укажите лимит в МБ, нажмите **Копировать файл** и вставьте готовую копию в чат. В неё войдёт только первая аудиодорожка. Проверьте звук перед отправкой.

## Обновление и возврат

1. Остановите запись, дождитесь сохранения MP4 и выйдите из Silune через трей. Сохраните прежний MSI и личную копию `%LOCALAPPDATA%\Pupue`. Видеофайлы скопируйте отдельно.
2. Запустите проверенный MSI. По умолчанию Silune устанавливается в `%LOCALAPPDATA%\Programs\Silune`. Проверьте папку записи и горячие клавиши. Windows Installer показывает номер **8.2.2** для Silune **1.0.2**.
3. Для возврата закройте Silune и сохраните новые данные отдельно. Удалите текущую версию, установите прежнюю и верните исходную копию профиля под той же учётной записью Windows.

<details>
<summary>Проверить автоматическую копию в новой папке</summary>

Автоматическая копия включает настройки, сочетания клавиш, правила и базу клипов с проектами, если они есть. Лимит базы составляет 512 МиБ. Видео и секретные ключи в копию не входят. Закройте Silune и выполните в PowerShell следующие команды. Укажите новую папку назначения.

```powershell
$profileDir = "$env:LOCALAPPDATA\Pupue"
$copy = "$env:USERPROFILE\Silune-restore-1.0.2"
Start-Process "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" -Wait -ArgumentList @(
    '--restore-desktop', "`"$profileDir\upgrade-backups\before-v1.0.2`"", "`"$copy`""
)
```

[Подробнее о восстановлении](docs/DESKTOP.md#checkpoint) · [Архив версий и установщиков](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

</details>

## Помощь

- Если запись прервалась, оставьте `.mp4.partial` в папке записи. Silune попробует восстановить целые фрагменты в отдельный файл с окончанием `recovered.mp4`.
- Для теста без захвата экрана и микрофона быстро нажмите **Настройки** десять раз подряд. В разделе **Настройки разработчика** откройте **Silune Lab → Проверить запись**. Проверка кодировщика доступна там же по кнопке **Проверить GPU**.
- Если запись не запускается, проверьте свободное место и попробуйте профиль 720p при 30 FPS с **H.264 · CPU**. В [отчёте по NVIDIA и AMD для 1.0.1](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md) приведены результаты коротких синтетических тестов. Частота кадров в конкретной игре зависит от нагрузки.
- Если главное окно не открывается, полностью закройте Silune и запустите `Silune.exe --silune`.

[Поддержка](SUPPORT.md) · [Команды CLI](docs/CLI.ru.md) · [Конфиденциальность](PRIVACY.md) · [Сообщить об ошибке](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Безопасность](SECURITY.md)

## Сборка из исходников

<details>
<summary>Проверки, сборка Rust и документация разработчика</summary>

Для настольного приложения нужны Windows x64, PowerShell 7, стабильный Rust MSVC, Visual Studio Build Tools с C++ и Windows SDK. Закройте Silune перед проверками. Запустите команды из корня репозитория.

```powershell
.\scripts\test_native_desktop.ps1 -Preview
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
.\scripts\build_camera.ps1
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Команда `build_camera.ps1` подготавливает компонент камеры для включения в EXE без установки в Windows. Выполняйте её в той же сессии PowerShell, что и `cargo build`. Cargo собирает `pupue.exe`. При упаковке файл получает имя `Silune.exe`. Для проверки отдельного сайта нужны Node.js и npm. Выполните `npm ci --prefix site`, `node site/build.mjs`, затем `node --test site/test.mjs` и откройте `site/dist/ru/index.html`.

Перед первой правкой прочитайте [правила участия](CONTRIBUTING.md). К исправлению приложите тест, к изменению интерфейса — скриншот с демонстрационными данными. Уберите из примеров серийные номера, профили и личные пути.

[Архитектура](docs/engineering/ARCHITECTURE.md) · [Интерфейс](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md) · [Сайт](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [Упаковка MSI](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Подготовка выпуска](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

[Проверки и ограничения](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md) · [План Silune 1.0.0](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md)

</details>

## Лицензии

Silune распространяется по [GPL-3.0-or-later](LICENSE). Условия исходного кода Pupue и порта Unibot приведены в [MIT](LICENSE-MIT-PUPUE.txt) и [NOTICE-UNIBOT](NOTICE-UNIBOT.md). См. также [сторонние компоненты](THIRD_PARTY_NOTICES.md) и [лицензию значков](desktop/assets/LICENSE-lucide.txt). Локальная копия доступна через `Silune.exe --licenses`.
