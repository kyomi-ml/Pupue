# Silune 7.1.0 · Windows x64

[Русский](#ru) · [English](#en) · [GitHub Releases](https://github.com/kyomi-ml/Silune/releases) · [Lab](LAB.md)

<a id="ru"></a>
## Первые пять минут

На GitHub эта сборка доступна как предварительный выпуск [v0.7.3](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3). Установщик, Windows и подписанные файлы сохраняют номер 7.1.0.

1. Скачайте [MSI для Windows x64](https://github.com/kyomi-ml/Silune/releases/download/v0.7.3/Silune-7.1.0-windows-x64.msi), [проверьте его](#verify) и запустите установщик. Откройте **Пуск → Silune**. Для автономного редактора запустите `.\Silune.exe --silune` из папки приложения. Интерфейсу нужен Microsoft Edge WebView2 Runtime.
2. На странице обзора выберите быстрый тест мыши. Двигайте мышь внутри поля 15 секунд. Сохраните два отчёта, проверьте длительность и число событий, затем сравните их. При потере фокуса повторите тест. Интервалы в Lab зависят от Windows и отрисовки.
3. Откройте «Профили». Сохраните именованный набор и добавьте его в избранное. Измените поле, затем нажмите `Ctrl+Z` и `Ctrl+Y`. В окне проверки можно выбрать поля для переноса в черновик. «Применить» сохраняет правки в профиль.
4. В «Копии и перенос» создайте копию сохранённых данных. Раскройте запись для просмотра даты, размера, числа наборов, списка файлов и результата проверки. Восстановление создаёт новую папку внутри `upgrade-backups`. Выберите отличающиеся поля и перенесите их в черновик. Старая копия без контрольных сумм сохраняется для ручного просмотра.
5. Нажмите `Ctrl+K` для поиска действий. В диагностике проверьте состояние соединения и отчёты. Карточки мыши и экрана иллюстративные. Для проверки конкретного устройства сверьте название в списке устройств Windows.

### Цветовой триггер

Откройте **Триггер → Захват**. Проверьте монитор, размер зоны, цвет и допуск. На вкладке **Срабатывание** выберите кнопку активации и режим. Нажмите **Применить**. В режиме `edge` клик происходит при появлении цвета. В режиме `hold` клики повторяются с заданным интервалом. Silune не перемещает указатель.

### Проверка сеанса в 7.1.0

Для теста выберите XButton 2, отключите постоянную активацию и примените настройки. Если открыт автономный редактор, закройте его и снова запустите Silune через «Пуск». В рабочем сеансе убедитесь, что плата подключена и триггер включён. Если сеанс на паузе, отпустите XButton 2 и нажмите **Продолжить**.

Обычный сеанс с платой позволяет проверить реакцию на один физический пиксель. Выберите **Silune Lab → Пиксель → Открыть окно теста**. Удерживайте XButton 2 над светлым полем до подсказки об отпускании. В [руководстве Lab](LAB.md#проверка-одного-пикселя) показаны все шесть этапов и пример результата.

Проверьте этапы 4 и 6. В обоих должно быть ноль кликов. Раскройте **Последний клик относительно удаления** и сравните время клика, отправки сброса и первого пустого кадра. Если клик и удаление попали в одну миллисекунду, Lab укажет порядок событий.

Статус **Наблюдение** означает, что Silune не отправляет клики. После тайм-аута в 3,5 секунды дождитесь подключения платы, отпустите кнопку активации и нажмите **Проверить и возобновить** в окне или трее. Если STOP не подтверждён, сначала проверьте подключение. Перезапуск приложения обычно не требуется.

### Обновление с 6.0.0 или 7.0.x

Silune проверяет целостность старого профиля до переноса. При первом сохранении в защищённом контрольной суммой профиле старая печать заменяется на v6. Поля наведения и компенсации отдачи удаляются. Настройки триггера и поддерживаемые изменения в черновике сохраняются. Снимок `before-v7.0` остаётся на месте. Для отката нужна копия старого профиля.

Закройте приложение через «STOP и выход» в трее. Сохраните копию всей папки `%LOCALAPPDATA%\Pupue` вне каталога установки, включая скрытые файлы. Установите MSI. Папка и ярлыки Silune сохраняют привычные имена. Для существующего исправного профиля при первом обычном запуске создаётся `upgrade-backups\before-v7.1`. Повторный запуск оставляет этот снимок на месте.

Копия содержит 23 переносимых поля, доступные параметры окна и интерфейса, метаданные библиотеки, черновик и именованные наборы. В неё не входят ключи, привязки устройств, история сеансов и отчёты Lab. Сохраните собственную полную копию для отката. Защищённые ключи привязаны к учётной записи Windows.

Для переноса наборов выберите «Выгрузить наборы». В файле `Silune.presets.json` хранятся имена и параметры. После выбора «Открыть файл» просмотрите значения и снимите ненужные флажки. Занятые имена пропускаются. Максимум девять наборов. Для обмена одним профилем доступен прежний формат JSON.

Windows-версия работает с подключённой совместимой платой. Образ, регистрация и мастер перепрошивки в поставку не входят. При обновлении состояние платы и её идентификаторы USB сохраняются. Используйте один экземпляр Silune за раз.

<a id="en"></a>
## First five minutes

GitHub lists this build as [pre-release v0.7.3](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3). The installer, Windows and signed records retain version 7.1.0.

1. Download the [Windows x64 MSI](https://github.com/kyomi-ml/Silune/releases/download/v0.7.3/Silune-7.1.0-windows-x64.msi), [verify it](#verify) and run the installer. Open **Start → Silune**. For the offline editor, run `.\Silune.exe --silune` from the installation folder. The interface requires Microsoft Edge WebView2 Runtime.
2. Start the 15-second mouse test from Overview. Move inside the test area, use the buttons and scroll. Save two runs, compare their duration and event count, then inspect the intervals in Lab. Repeat a run if the window lost focus. These are events delivered to the window.
3. Save a named preset in Profiles. Compare two presets, select individual fields, copy them to the draft and review before applying. Use `Ctrl+Z` and `Ctrl+Y` for undo and redo. Use `Ctrl+K` to find actions.
4. Under **Backups and transfer**, create a backup, expand it to see its size, contents and verification status, then restore to a separate folder. Select the changes you want to apply to the draft. Earlier backups without checksums remain available for manual inspection.
5. Export a collection as `Silune.presets.json`. Review the names and settings before sharing. Open the file to choose presets for import. Existing names are skipped and the library holds up to nine presets. Single-profile JSON remains supported.

### Colour trigger

Open **Trigger** and review the monitor, capture area, colour and tolerance. Select the activation button and trigger mode, then choose **Apply**. The `edge` mode clicks when the colour appears. The `hold` mode repeats clicks at the configured interval. Silune leaves pointer movement to you.

### Checking a session in 7.1.0

For this test, choose XButton 2, turn off always-on mode and apply your changes. If you are in the offline editor, close it and start Silune again from the Start menu. In the live session, check that the board is connected and the trigger is on. If paused, release XButton 2 and select **Resume**.

Open **Silune Lab → Pixel → Open test window**. Hold XButton 2 over the light pad until the release prompt. The test checks six phases, including a pixel outside the detection zone and two appearances at the center. The [example report](../media/pixel-7.png) uses sample data. The times include Windows event delivery. Manual clicks also count.

Check for zero clicks in stages 4 and 6. Expand the last-click row to compare each click with the reset sent by the PC and the first captured frame without a match. If two events share a millisecond, Lab still shows which came first.

**Monitoring only** means Silune has stopped sending clicks. If the board misses its 3.5-second response deadline, wait for the connection, release the activation button and choose **Check and resume** in the editor or tray. Check the USB connection first if STOP is unconfirmed.

### Upgrading from 6.0.0 or 7.0.x

Silune verifies the original profile before migration. Saving a sealed profile removes legacy pointer and recoil fields and writes a v6 seal. Trigger settings and supported draft edits carry over. The existing `before-v7.0` checkpoint stays in place. Keep your original profile for rollback.

Exit Silune through the notification area. Keep a private copy of the entire `%LOCALAPPDATA%\Pupue` directory, including hidden files. Run the new MSI. Every Windows package uses this profile directory unless you set an isolated location. On the first normal launch with a valid existing profile, Silune creates `upgrade-backups\before-v7.1` and preserves it when you reopen the editor.

Checkpoints include 23 portable fields, available window and interface preferences, library metadata, draft and named presets. Keep a separate full copy for keys, device bindings, session history and Lab reports. Windows-protected keys depend on the original user account. To roll back, exit Silune, keep your latest changes separately, remove the newer MSI, install the earlier version and restore the old private data directory under the same Windows account.

The desktop edition works with a compatible, already configured board. This release has no firmware image, programmer or board registration. Device illustrations are examples. Check the Windows device list for the actual model.

<a id="verify"></a>
## Проверка загрузки / Verify the download

В команде проверки оставьте исходный тег сборки `refs/tags/v7.1.0` из аттестации GitHub. У MSI и EXE нет подписи издателя Authenticode. Windows может показать предупреждение. Откройте PowerShell в папке загрузки. Команды сверяют SHA-256 установщика и проверяют его происхождение через [GitHub CLI](https://cli.github.com/manual/gh_attestation_verify). Если проверка завершилась ошибкой, не запускайте установщик.

Keep the original build ref `refs/tags/v7.1.0` recorded in the GitHub attestation. The MSI and EXE have no Authenticode publisher signature. Windows may show an unknown publisher warning. Open PowerShell in your download folder. These commands compare the installer’s SHA-256 and verify its build provenance using [GitHub CLI](https://cli.github.com/manual/gh_attestation_verify). Stop if either check fails.

```powershell
$file = ".\Silune-7.1.0-windows-x64.msi"
$expected = 'a607c369173e2f120197b58dd604cc11561b47828b3c4d44fb7e8fbd95212aa0'
if ($expected -notmatch '^[a-f0-9]{64}$') { throw 'MSI digest unavailable' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash -ne $expected) { throw "SHA-256 mismatch" }
gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v7.1.0 --source-digest aa66ae6f44eef6379714a1b6d8027c6b83b82fc7
if ($LASTEXITCODE) { throw "Provenance verification failed" }
```

[Подписанный манифест сборки / Signed build manifest](https://github.com/kyomi-ml/Silune/blob/master/docs/releases/v7.1.0/pupue.release.json)

## Командная строка / Command line

Команды выполняются из папки приложения. Для восстановления выберите новое имя каталога. Существующие каталоги программа оставит без изменения.

Run the commands from the application directory. Restore requires a new destination under an existing directory. The operation reads the checkpoint and leaves the active profile in place.

```powershell
.\Silune.exe --distribution-info | Out-String
$data = Join-Path $env:LOCALAPPDATA 'Pupue'
.\Silune.exe --restore-desktop "$data\upgrade-backups\before-v7.1" "$data\restored-7" | Out-String
```

[Поддержка / Support](../SUPPORT.md) · [CLI](CLI.en.md) · [Конфиденциальность / Privacy](../PRIVACY.md)
