# Silune 6.0.0 · руководство / user guide

[Русский](#ru) · [English](#en) · [Стабильная версия / Stable 6.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0) · [Каталог / Devices](DEVICES.md)

<a id="ru"></a>

## Русский

**Silune 6.0.0 для Windows x64** объединяет редактор профилей, тесты мыши и экрана и диагностику платы. Для работы интерфейса нужен Microsoft Edge WebView2 Runtime. Мышь и экран можно проверить без контроллера.

1. Скачайте [установщик MSI](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.msi) или [архив ZIP](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.zip) и подходящий файл `.sha256` из [выпуска 6.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0).
2. [Сверьте контрольную сумму](../SECURITY.md#verify-silune-600). При обновлении завершите сеанс через «STOP и выход», сохраните предыдущий установщик и сделайте приватную копию папки `%LOCALAPPDATA%\Pupue`.
3. Запустите MSI или извлеките весь ZIP в отдельную папку. Для просмотра редактора без подключения платы следуйте инструкции ниже.

[Подробное руководство](GUIDE.ru.md) · [Команды](CLI.ru.md) · [Настройки окна](DESKTOP.md) · [Выпуск 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0)

### Найти установленную Silune

В меню «Пуск» выберите **Silune**. По умолчанию Windows устанавливает версию 6.0.0 в `%LOCALAPPDATA%\Programs\Silune`. В установке и распакованном архиве исполняемый файл называется `Silune.exe`. Обычный запуск по-прежнему использует профиль из `%LOCALAPPDATA%\Pupue`. Переименовывать папку данных при обновлении не нужно.

Чтобы увидеть свой привычный профиль в автономном редакторе, завершите сеанс через трей, откройте PowerShell и выполните

```powershell
& "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" --silune
```

### Открыть редактор в отдельном профиле

Распакованная версия по умолчанию использует тот же профиль, что и установленная. Чтобы попробовать новые настройки отдельно, сначала закройте редактор или завершите активный сеанс через «STOP и выход». При неподтверждённом STOP сначала добейтесь подтверждения остановки.

Откройте **новое** окно PowerShell в папке с `Silune.exe`. После [сборки из исходников](../README.md#сборка-из-исходников) запустите команды из корня проекта и в первой строке подставьте `.\target\release\pupue.exe`.

```powershell
$exe = (Resolve-Path -LiteralPath '.\Silune.exe' -ErrorAction Stop).Path
$testDir = Join-Path ([System.IO.Path]::GetTempPath()) ("Silune-" + [guid]::NewGuid().ToString("N"))
$env:PUPUE_DATA_DIR = (New-Item -ItemType Directory -Path $testDir -ErrorAction Stop).FullName
& $exe --version | Out-String
& $exe --silune
```

Ожидаемый вывод — `Silune 6.0.0`. Если видите другую версию, укажите путь к нужной сборке. `--silune` открывает автономный редактор. Команда задаёт отдельный путь для данных release-сборки в текущем сеансе PowerShell. Чтобы повторно открыть тот же тестовый профиль, выполните `& $exe --silune` в этом окне. Для возврата к обычному запуску закройте редактор и это окно PowerShell. Тестовые файлы останутся в `$testDir`. Переменная не изолирует системные настройки, поэтому при знакомстве не включайте автозапуск и не запускайте мастер записи прошивки.

### Подготовить локальный комплект для проверки

Этот шаг нужен разработчику, которому требуется проверить упаковку. После сборки доверенного `pupue.exe` версии 6.0.0 для Windows x64 выполните из корня проекта следующую команду.

```powershell
.\scripts\build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

Скрипт сверяет версию, создаёт неподписанные MSI и ZIP, проверяет их содержимое и сохраняет их вместе с `Silune.exe` и `SHA256SUMS.txt` в `dist\Silune-<версия из Cargo.toml>-QA`. Существующую папку он не перезаписывает. Штатный сборщик MSI при необходимости загружает WiX 3.14.1 и сверяет контрольную сумму. Для локального WiX задайте `-WixDir`. Сборка не устанавливает приложение и не публикует файлы. Контрольные суммы помогают сравнить файлы с исходной сборкой, но не удостоверяют издателя.

### Что попробовать

[Фильм со звуком · 48 секунд](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4) · [Обзор](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/overview-6.png) · [Silune Lab](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/lab-6.png) · [Дисплей](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/capture-6.png) · [Настройки](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/settings-6.png) · [Проверенные устройства](DEVICES.md)

Для [проверки сайта](https://github.com/kyomi-ml/Silune/blob/v6.0.0/site/README.md) выполните `node site/build.mjs` из корня проекта. Откройте `site/dist/ru/index.html` и нажмите «Смотреть 6.0».

| В редакторе | Что сделать | Что проверить |
| --- | --- | --- |
| Настройки → Персонализация | Открыть знакомство с Silune и выбрать язык | Список найденных Windows устройств и проверка платы показаны отдельно. Редактор открывается и без контроллера. |
| Silune Lab → Мышь | Выбрать 15 секунд и нажать «Начать». Двигать мышь в поле, нажать кнопки, прокрутить колесо | Видны траектория и счётчики. Клавиша `Esc` или потеря фокуса завершает измерение. |
| Silune Lab → Отчёты | Сохранить результат, повторить тест при тех же условиях, сравнить и экспортировать сводку | Видны интервалы, пропуски и статистика кнопок. Можно посмотреть запись движения. |
| Silune Lab → Экран | Переключать заливки, градиент и движущуюся полосу. Нажать `Esc` для выхода из развёрнутого режима | Заливки помогают заметить пиксели, градиент показывает переходы, полоса помогает увидеть рывки. |
| Настройки → Размер виджета | Выбрать размер и открыть «Компактное окно». Попробовать закрепление и возврат | Доступны Nano, Mini, Compact и классический размер. |
| Настройки → Звуки интерфейса | Включить звуки приложения и интерфейса, отрегулировать громкость, прослушать пример | После повторного запуска в том же профиле проверьте свои предпочтения, масштаб и уменьшение движения. |

В настройках есть русский, английский, немецкий, французский, испанский, португальский, турецкий, упрощённый китайский, японский и корейский языки, а также автоматический выбор. Вспомогательные окна и системные сообщения могут оставаться на русском или английском.

### Как читать отчёт

Частота в Lab основана на движениях, которые получает окно WebView2. Расчёт использует положительные интервалы до 50 мс включительно. Длинные паузы и повторяющиеся временные метки считаются отдельно. Показатель P95 означает, что около 95% учтённых интервалов не превысили указанное время. Пары нажатий с интервалом до 250 мс включают намеренные двойные клики. Для частоты опроса USB и полной задержки ввода нужны отдельные измерения.

Сохраняйте отчёт только при необходимости. В `lab-reports.json` помещается до 12 тестов с датой и выборкой траектории. Для передачи доступны сводки JSON, CSV, PNG и PDF без даты, путей, идентификаторов устройств и траектории. Проверьте содержимое перед публикацией. Если экспорт недоступен, проверьте разрешения загрузки WebView2.

### Проверка обновления и возврат

При обычном запуске release-сборки на существующем корректном профиле редактор пытается один раз сохранить переносимые параметры и доступные записи интерфейса в `upgrade-backups\before-v6` внутри профиля. Ключей, полного профиля и результатов Lab в этой копии нет. Ошибка создания снимка не блокирует открытие приложения. Сохраните собственную копию перед обновлением.

При возврате закройте приложение, отдельно сохраните новые данные и восстановите предыдущую сборку. При необходимости восстановите прежний каталог данных из своей копии под той же учётной записью Windows. Возврат приложения не меняет прошивку. [Подробности](GUIDE.ru.md#обновление-и-возврат)

Для сообщения об ошибке укажите версию, масштаб Windows и интерфейса, способ запуска, шаги и результат. Уберите приватные данные. [Обычная ошибка](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Отчёт об устройстве](DEVICES.md) · [Уязвимость](../SECURITY.md)

<a id="en"></a>

## English

**Silune 6.0.0 for Windows x64** includes a profile editor, mouse and display tests and controller diagnostics. The desktop editor requires the Microsoft Edge WebView2 Runtime. The mouse and display tests work without a controller.

1. Download the [MSI installer](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.msi) or the [portable ZIP](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.zip) and the corresponding `.sha256` file from the [6.0.0 release](https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0).
2. [Verify the checksum](../SECURITY.md#verify-silune-600). Before upgrading, quit the tray session using “STOP и выход”, keep your previous installer and make a private backup of `%LOCALAPPDATA%\Pupue`.
3. Run the MSI or extract the entire ZIP into its own folder. Follow the offline launch instructions below to explore the editor without a controller.

[Command reference](CLI.en.md) · [5.0.0 release](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0)

### Find the installed app

Choose **Silune** in the Start menu. The default installation folder for 6.0.0 is `%LOCALAPPDATA%\Programs\Silune`. The installed and extracted packages both use `Silune.exe`. Your existing profile remains in `%LOCALAPPDATA%\Pupue`. Leave this folder in place when upgrading.

To inspect your existing profile offline, quit the tray session and run this command in PowerShell.

```powershell
& "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" --silune
```

### Open a separate test profile

The portable and installed packages share the Windows profile by default. To try new settings separately, first close the editor or quit the tray session with “STOP и выход”. If STOP remains unconfirmed, verify an idle controller before continuing.

Open a **new** PowerShell window in the folder containing `Silune.exe`. If you [built from source](../README.en.md#development), start in the repository root instead and use `.\target\release\pupue.exe` in the first line.

```powershell
$exe = (Resolve-Path -LiteralPath '.\Silune.exe' -ErrorAction Stop).Path
$testDir = Join-Path ([System.IO.Path]::GetTempPath()) ("Silune-" + [guid]::NewGuid().ToString("N"))
$env:PUPUE_DATA_DIR = (New-Item -ItemType Directory -Path $testDir -ErrorAction Stop).FullName
& $exe --version | Out-String
& $exe --silune
```

The expected version string is `Silune 6.0.0`. If it differs, select the correct build. The `--silune` flag opens the offline editor. The environment variable gives release builds a separate profile directory within this PowerShell session. To reopen the same test profile, run `& $exe --silune` again in the same window. Close the editor and that shell to return to the normal launch path. Test files remain in `$testDir`. The variable does not isolate system preferences. Leave startup integration and firmware writing untouched during this walkthrough.

### Prepare a local QA package

Developers testing the packaging process can run the following command from the repository root after building a trusted Windows x64 release executable for version 6.0.0.

```powershell
.\scripts\build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

The script checks versions, builds unsigned MSI and ZIP packages, verifies their contents and places them next to `Silune.exe` and `SHA256SUMS.txt` in `dist\Silune-<version from Cargo.toml>-QA`. It refuses to overwrite an existing directory. The standard MSI builder downloads WiX 3.14.1 if needed and checks its checksum. Use `-WixDir` for an existing local copy of WiX. No installation or publication takes place. Checksums compare files against the original build and cannot establish publisher identity.

### Try these workflows

[Film with sound · 48 seconds](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4) · [Overview](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/overview-6.png) · [Silune Lab](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/lab-6.png) · [Display](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/capture-6.png) · [Settings](https://github.com/kyomi-ml/Silune/blob/v6.0.0/media/settings-6.png) · [Device test records](DEVICES.md)

To [preview the website](https://github.com/kyomi-ml/Silune/blob/v6.0.0/site/README.md), run `node site/build.mjs` from the repository root, open `site/dist/index.html` and select **Watch 6.0**.

| In the editor | Action | What to look for |
| --- | --- | --- |
| Settings → Personalisation | Replay the welcome tour and select a language | Windows device discovery and a manual controller check appear separately. You can continue offline. |
| Silune Lab → Mouse | Select 15 seconds and press Start. Move inside the test area, press buttons and scroll | Watch the trace and counters. `Esc` or a loss of window focus ends the test. |
| Silune Lab → Reports | Save the result, repeat under the same conditions, compare and export a summary | Inspect intervals, pauses and button statistics. Replay the sampled movement. |
| Silune Lab → Display | Cycle through solid colours, the gradient and the moving bar. Press `Esc` to exit the expanded view | Inspect individual pixels, visible banding and uneven motion. |
| Settings → Widget size | Pick a size and open the compact window. Try pinning it and returning to the editor | Nano, Mini, Compact and the classic size are available. |
| Settings → Interface sounds | Enable app and interface sounds, adjust the level and play a sample | Reopen the same test profile and check your preferences, scaling and reduced motion. |

The language picker includes Russian, English, German, French, Spanish, Portuguese, Turkish, Simplified Chinese, Japanese, Korean and automatic selection. Some supporting windows and system messages may still use English or Russian.

### Read the report

Lab measures movement events received by the WebView2 window. The calculation uses positive intervals up to and including 50 ms. Longer pauses and equal timestamps are counted separately. A P95 of 8 ms means about 95% of the included intervals were at most 8 ms. The rapid-pair count includes intentional double clicks within 250 ms. USB polling and end-to-end latency need separate measurements.

Save only the results you need. The local `lab-reports.json` file holds up to 12 tests including their dates and sampled paths. Exported JSON, CSV, PNG and PDF summaries omit dates, paths, device IDs and movement traces. Inspect each export before sharing it. Check WebView2 download permissions if no file appears.

### Upgrades and recovery

When a release build opens a valid existing profile, it attempts a one-time snapshot of portable settings and available desktop records in `upgrade-backups\before-v6` inside the profile folder. The snapshot excludes credentials, the full profile and Lab tests. A failed snapshot does not prevent launch. Keep your own full backup before upgrading.

To return to the previous version, close the app, preserve new work separately and reinstall the previous build. Restore your original profile backup under the same Windows account if needed. Application rollback leaves firmware unchanged. [Recovery guide](../README.en.md#upgrade-and-recovery)

When filing a report, include the version, Windows and editor scaling, launch mode, steps and outcome. Remove private details. [Bug report](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Device report](DEVICES.md) · [Private security report](../SECURITY.md)
