# Silune 7.0.0 · Windows x64

[Русский](#ru) · [English](#en) · [GitHub Releases](https://github.com/kyomi-ml/Silune/releases) · [Lab](LAB.md)

<a id="ru"></a>
## Первые пять минут

1. Выберите MSI для установки из меню «Пуск» или распакуйте ZIP в новую папку. Для автономного редактора запустите `Silune.exe --silune`. Интерфейсу нужен Microsoft Edge WebView2 Runtime.
2. На странице обзора выберите быстрый тест мыши. Двигайте мышь внутри поля 15 секунд. Сохраните два отчёта, проверьте длительность и число событий, затем сравните их. При потере фокуса повторите тест. Интервалы в Lab зависят от Windows и отрисовки.
3. Откройте «Профили». Сохраните именованный набор и добавьте его в избранное. Измените поле, затем нажмите `Ctrl+Z` и `Ctrl+Y`. В окне проверки можно выбрать поля для переноса в черновик. «Применить» сохраняет правки в профиль.
4. В «Копии и перенос» создайте копию сохранённых данных. Раскройте запись для просмотра даты, размера, числа наборов, списка файлов и результата проверки. Восстановление создаёт новую папку внутри `upgrade-backups`. Выберите отличающиеся поля и перенесите их в черновик. Старая копия без контрольных сумм сохраняется для ручного просмотра.
5. Нажмите `Ctrl+K` для поиска действий. В диагностике проверьте состояние соединения и отчёты. Карточки мыши и экрана иллюстративные. Для проверки конкретного устройства сверьте название в списке устройств Windows.

### Обновление с 6.0.0

Закройте приложение через «STOP и выход» в трее. Сохраните копию всей папки `%LOCALAPPDATA%\Pupue` вне каталога установки, включая скрытые файлы. Установите MSI. Папка и ярлыки Silune сохраняют привычные имена. Для существующего исправного профиля при первом обычном запуске создаётся `upgrade-backups\before-v7.0`. Повторный запуск оставляет этот снимок на месте.

Копия содержит 23 переносимых поля, доступные параметры окна и интерфейса, метаданные библиотеки, черновик и именованные наборы. В неё не входят ключи, привязки устройств, история сеансов и отчёты Lab. Сохраните собственную полную копию для отката. Защищённые ключи привязаны к учётной записи Windows.

Для переноса наборов выберите «Выгрузить наборы». В файле `Silune.presets.json` хранятся имена и параметры. После выбора «Открыть файл» просмотрите значения и снимите ненужные флажки. Занятые имена пропускаются. Максимум девять наборов. Для обмена одним профилем доступен прежний формат JSON.

Windows-версия работает с подключённой совместимой платой. Образ, регистрация и мастер перепрошивки в поставку не входят. При обновлении состояние платы и её идентификаторы USB сохраняются. Используйте один экземпляр Silune за раз.

<a id="en"></a>
## First five minutes

1. Choose the MSI for a regular installation. Extract the entire ZIP into a new folder for a portable installation. Run `Silune.exe --silune` for the offline editor. The interface requires Microsoft Edge WebView2 Runtime.
2. Start the 15-second mouse test from Overview. Move inside the test area, use the buttons and scroll. Save two runs, compare their duration and event count, then inspect the intervals in Lab. Repeat a run if the window lost focus. These are events delivered to the window.
3. Save a named preset in Profiles. Compare two presets, select individual fields, copy them to the draft and review before applying. Use `Ctrl+Z` and `Ctrl+Y` for undo and redo. Use `Ctrl+K` to find actions.
4. Under **Backups and transfer**, create a backup, expand it to see its size, contents and verification status, then restore to a separate folder. Select the changes you want to apply to the draft. Earlier backups without checksums remain available for manual inspection.
5. Export a collection as `Silune.presets.json`. Review the names and settings before sharing. Open the file to choose presets for import. Existing names are skipped and the library holds up to nine presets. Single-profile JSON remains supported.

### Upgrading from 6.0.0

Exit Silune through the notification area. Keep a private copy of the entire `%LOCALAPPDATA%\Pupue` directory, including hidden files. Run the new MSI. Every Windows package uses this profile directory unless you set an isolated location. On the first normal launch with a valid existing profile, Silune creates `upgrade-backups\before-v7.0` and preserves it when you reopen the editor.

Checkpoints include 23 portable fields, available window and interface preferences, library metadata, draft and named presets. Keep a separate full copy for keys, device bindings, session history and Lab reports. Windows-protected keys depend on the original user account. To roll back, exit Silune, keep your latest changes separately, remove the newer MSI, install the earlier version and restore the old private data directory under the same Windows account.

The desktop edition works with a compatible, already configured board. This release has no firmware image, programmer or board registration. Device illustrations are examples. Check the Windows device list for the actual model.

## Проверка загрузки / Verify the download

У EXE и MSI отсутствует подпись издателя Authenticode. Windows может вывести предупреждение. Скачайте файл и соответствующую контрольную сумму из одного выпуска. Если проверка не прошла, остановитесь.

The EXE and MSI have no Windows Authenticode publisher signature. Download the package and matching checksum from the same GitHub release. The following PowerShell commands verify the MSI using GitHub CLI. Stop on any failure.

```powershell
$file = ".\Silune-7.0.0-windows-x64.msi"
$expected = (Get-Content -Raw -LiteralPath "$file.sha256" -ErrorAction Stop).Trim().Split(" ")[0]
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw "SHA-256 mismatch" }
gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml
if ($LASTEXITCODE) { throw "Provenance verification failed" }
```

## Командная строка / Command line

Команды выполняются из папки приложения. Для восстановления выберите новое имя каталога. Существующие каталоги программа оставит без изменения.

Run the commands from the application directory. Restore requires a new destination under an existing directory. The operation reads the checkpoint and leaves the active profile in place.

```powershell
.\Silune.exe --distribution-info | Out-String
$data = Join-Path $env:LOCALAPPDATA 'Pupue'
.\Silune.exe --restore-desktop "$data\upgrade-backups\before-v7.0" "$data\restored-7" | Out-String
```

[Поддержка / Support](../SUPPORT.md) · [CLI](CLI.en.md) · [Конфиденциальность / Privacy](../PRIVACY.md)
