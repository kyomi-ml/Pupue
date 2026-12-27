# Silune 6.0.0 · локальная проверка / local testing

[Русский](#ru) · [English](#en) · [Стабильная версия / Stable 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) · [Каталог / Devices](DEVICES.md)

<a id="ru"></a>

## Русский

**6.0.0 — кандидат для локальной проверки.** Для повседневной работы доступен [публичный выпуск 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0). У него отдельные [руководство](GUIDE.ru.md), [справка по командам](CLI.ru.md) и [результаты проверки](engineering/QA-5.0.0.md). Эти результаты относятся к 5.0.0.

### Найти установленную Silune

В меню «Пуск» выберите **Silune**. По умолчанию Windows устанавливает версию 6.0.0 в `%LOCALAPPDATA%\Programs\Silune`. В установке и распакованном архиве исполняемый файл называется `Silune.exe`. Обычный запуск по-прежнему использует профиль из `%LOCALAPPDATA%\Pupue`. Переименовывать папку данных при обновлении не нужно.

Чтобы увидеть свой привычный профиль в автономном редакторе, завершите сеанс через трей, откройте PowerShell и выполните

```powershell
& "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" --silune
```

### Открыть редактор в отдельном профиле

Понадобятся Windows x64, Microsoft Edge WebView2 Runtime и локальная сборка. Плата для этих шагов не нужна. Распакованная версия по умолчанию использует тот же профиль, что и установленная. **Перед проверкой завершите активный сеанс через «STOP и выход»**. При неподтверждённом STOP сначала добейтесь подтверждения остановки. Если вы будете проверять обновление, заранее сохраните предыдущий установщик и приватную копию всего `%LOCALAPPDATA%\Pupue`.

Откройте **новое** окно PowerShell в корне проекта. Пример использует готовую папку локальной сборки. После [сборки из исходников](../README.md#сборка-из-исходников) в первой строке замените путь на `.\target\release\pupue.exe`. В распакованном архиве укажите путь к `Silune.exe` в этой папке.

```powershell
$exe = (Resolve-Path -LiteralPath '.\dist\Silune-6.0.0-QA\Silune.exe' -ErrorAction Stop).Path
$testDir = Join-Path ([System.IO.Path]::GetTempPath()) ("Silune-" + [guid]::NewGuid().ToString("N"))
$env:PUPUE_DATA_DIR = (New-Item -ItemType Directory -Path $testDir -ErrorAction Stop).FullName
& $exe --version | Out-String
& $exe --silune
```

Ожидаемый вывод — `Silune 6.0.0`. Если видите другую версию, укажите путь к нужной сборке. `--silune` открывает автономный редактор. Команда задаёт отдельный путь для данных release-сборки в текущем сеансе PowerShell. Чтобы повторно открыть тот же тестовый профиль, выполните `& $exe --silune` в этом окне. Для возврата к обычному запуску закройте редактор и это окно PowerShell. Тестовые файлы останутся в `$testDir`. Переменная не изолирует системные настройки, поэтому при знакомстве не включайте автозапуск и не запускайте мастер записи прошивки.

Если готовой папки нет, используйте сборку из исходников. Локальный MSI меняет установленное приложение. Для знакомства достаточно отдельного каталога или распакованного ZIP. Файлы из разных выпусков держите раздельно.

### Подготовить локальный комплект для проверки

Этот шаг нужен разработчику, которому требуется проверить упаковку. После сборки доверенного `pupue.exe` версии 6.0.0 для Windows x64 выполните из корня проекта следующую команду.

```powershell
.\scripts\build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

Скрипт сверяет версию, создаёт неподписанные MSI и ZIP, проверяет их содержимое и сохраняет их вместе с `Silune.exe` и `SHA256SUMS.txt` в `dist\Silune-6.0.0-QA`. Существующую папку он не перезаписывает. Штатный сборщик MSI при необходимости загружает WiX 3.14.1 и сверяет контрольную сумму. Для локального WiX задайте `-WixDir`. Сборка не устанавливает приложение и не публикует файлы. Контрольные суммы помогают сравнить файлы с исходной сборкой, но не удостоверяют издателя.

### Что попробовать

[Фильм со звуком · 48 секунд](../media/silune-6.mp4) · [Обзор](../media/overview-6.png) · [Silune Lab](../media/lab-6.png) · [Размеры ULX Lion / Medium](ULX.md) · [Монитор ZOWIE](ZOWIE.md)

Для [проверки сайта](../site/README.md) выполните `node site/build.mjs` из корня проекта. Русская версия откроется из `site/dist/ru/index.html`. Оба ролика доступны в `site/dist/ru/features/index.html`, исходный фильм 6.0.0 находится в `media/silune-6.mp4`.

| В редакторе | Что сделать | Что проверить |
| --- | --- | --- |
| Настройки → Персонализация | Открыть знакомство с Silune и выбрать язык | Список найденных Windows устройств и проверка платы показаны отдельно. Редактор открывается и без контроллера. |
| Silune Lab → Мышь | Выбрать 15 секунд и нажать «Начать». Двигать мышь в поле, нажать кнопки, прокрутить колесо | Видны траектория и счётчики. Клавиша `Esc` или потеря фокуса завершает измерение. |
| Silune Lab → Отчёты | Сохранить результат, повторить тест при тех же условиях, сравнить и экспортировать сводку | Видны интервалы, пропуски и статистика кнопок. Можно посмотреть запись движения. |
| Silune Lab → Экран | Переключать заливки, градиент и движущуюся полосу. Нажать `Esc` для выхода из развёрнутого режима | Заливки помогают заметить пиксели, градиент показывает переходы, полоса помогает увидеть рывки. |
| Настройки → Модель для просмотра | Открыть 3D, перетащить модель или нажать стрелки. Нажать `Home` для сброса | Можно переключаться между мышью и экраном. Без WebGL остаётся статичная иллюстрация. |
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

**6.0.0 is a local release candidate.** For everyday use, install the [public 5.0.0 release](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0). Its [command reference](CLI.en.md) and [verification report](engineering/QA-5.0.0.md) cover 5.0.0 only.

### Find the installed app

Choose **Silune** in the Start menu. The default installation folder for 6.0.0 is `%LOCALAPPDATA%\Programs\Silune`. The installed and extracted packages both use `Silune.exe`. Your existing profile remains in `%LOCALAPPDATA%\Pupue`. Leave this folder in place when upgrading.

To inspect your existing profile offline, quit the tray session and run this command in PowerShell.

```powershell
& "$env:LOCALAPPDATA\Programs\Silune\Silune.exe" --silune
```

### Open a separate test profile

Use Windows x64, Microsoft Edge WebView2 Runtime and a local release build. All steps below work without a controller. The portable and installed packages share the Windows user profile by default. **Quit the active tray session with STOP и выход**. If STOP remains unconfirmed, verify an idle controller before continuing. Before testing an upgrade, keep the previous installer and a private copy of the entire `%LOCALAPPDATA%\Pupue` folder.

Open a **new** PowerShell window at the repository root. The example uses an existing local QA build. If you [built from source](../README.en.md#development), change the path in the first line to `.\target\release\pupue.exe`. If testing an extracted ZIP, use the path to its `Silune.exe`.

```powershell
$exe = (Resolve-Path -LiteralPath '.\dist\Silune-6.0.0-QA\Silune.exe' -ErrorAction Stop).Path
$testDir = Join-Path ([System.IO.Path]::GetTempPath()) ("Silune-" + [guid]::NewGuid().ToString("N"))
$env:PUPUE_DATA_DIR = (New-Item -ItemType Directory -Path $testDir -ErrorAction Stop).FullName
& $exe --version | Out-String
& $exe --silune
```

The expected version string is `Silune 6.0.0`. If it differs, select the correct build. The `--silune` flag opens the offline editor. The environment variable gives release builds a separate profile directory within this PowerShell session. To reopen the same test profile, run `& $exe --silune` again in the same window. Close the editor and that shell to return to the normal launch path. Test files remain in `$testDir`. The variable does not isolate system preferences. Leave startup integration and firmware writing untouched during this walkthrough.

If the QA directory is absent, use a source build. Installing a local MSI changes the installed application. A separate folder or extracted ZIP is sufficient to explore the editor. Keep files from each version together.

### Prepare a local QA package

Developers testing the packaging process can run the following command from the repository root after building a trusted Windows x64 release executable for version 6.0.0.

```powershell
.\scripts\build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

The script checks versions, builds unsigned MSI and ZIP packages, verifies their contents and places them next to `Silune.exe` and `SHA256SUMS.txt` in `dist\Silune-6.0.0-QA`. It refuses to overwrite an existing directory. The standard MSI builder downloads WiX 3.14.1 if needed and checks its checksum. Use `-WixDir` for an existing local copy of WiX. No installation or publication takes place. Checksums compare files against the original build and cannot establish publisher identity.

### Try these workflows

[Film with sound · 48 seconds](../media/silune-6.mp4) · [Overview](../media/overview-6.png) · [Silune Lab](../media/lab-6.png) · [ULX Lion / Medium dimensions](ULX.md) · [ZOWIE display](ZOWIE.md)

To [preview the website](../site/README.md), run `node site/build.mjs` from the repository root and open `site/dist/index.html`. Both videos are available in `site/dist/features/index.html`. The source film is `media/silune-6.mp4`.

| In the editor | Action | What to look for |
| --- | --- | --- |
| Settings → Personalisation | Replay the welcome tour and select a language | Windows device discovery and a manual controller check appear separately. You can continue offline. |
| Silune Lab → Mouse | Select 15 seconds and press Start. Move inside the test area, press buttons and scroll | Watch the trace and counters. `Esc` or a loss of window focus ends the test. |
| Silune Lab → Reports | Save the result, repeat under the same conditions, compare and export a summary | Inspect intervals, pauses and button statistics. Replay the sampled movement. |
| Silune Lab → Display | Cycle through solid colours, the gradient and the moving bar. Press `Esc` to exit the expanded view | Inspect individual pixels, visible banding and uneven motion. |
| Settings → Model viewer | Open 3D, drag the model or use the arrow keys. Press `Home` to reset | Switch between the mouse and display. A static illustration is available if WebGL fails. |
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
