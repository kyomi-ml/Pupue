# Состояние переноса Pupue 3.1.11 → Rust 4.0.0

> ## Актуальное обновление — 22.12.2026
>
> После первого релиза реализованы выбранные пункты 1, 3, 4, 5, 9–14, 16–20 (нумерация из списка идей в чате). Прежние строки матрицы про «компактный TUI», неподключённые pacing-модули и непроверяемую подпись **устарели** — актуальная картина ниже.
>
> **Интерфейс:** интерактивный рантайм теперь **только системный трей** — иконка + контекстное меню + balloon-уведомления + tooltip; TUI не открывается. **Один билд:** `pupue.exe` — GUI-subsystem без консоли при обычном запуске (трей); с CLI-аргументами из терминала подключается к консоли родителя. Отдельный `pupue-tray.exe` удалён. Конфиг — `%LOCALAPPDATA%\Pupue\config.json`, дефолт вшит из `builds\config.json` (портируемая копия); firmware bundle вшит и распаковывается в AppData. Полный редактор настроек заменён `config.json` (открывается из меню); в меню есть пауза, триггер, смена гейта, отчёт, прошивка, состояние, справка и выход. `--seconds N` — headless без трея/TUI.
>
> **Реализовано в коде:**
> - F-03: refresh ≤ TTL/2 (20 мс floor для TTL 50 мс) + firmware удерживает `trgWasPresent` через TTL-истечение; A-01: nonce коммитится только после валидного PONG.
> - F-05: EEPROM **v3** с pause% (22-байтная запись, commit/CRC, миграция v1/v2, генерация); STATS byte 35 парсится как `pause_pct`. F-08: unpin снимает pin-trust и требует нового обучения; `learnedMask` отделён от `pinned`.
> - **Иконка/тема:** `assets/app.ico` (из `KyoProd\icons\02-triggerbot.png`, 16–256 px) собрана в `assets/app.rc` и вшита `build.rs` (Win32 ICON + VERSIONINFO); трей грузит тот же ресурс 1. Контекстное меню тёмное через uxtheme `SetPreferredAppMode(ForceDark)`+`FlushMenuThemes`. Успешная сборка проверена: `VersionInfo` = Pupue 4.0.0.0, `ExtractIconEx` возвращает 1 иконку.
> - **Ошибки прошивки:** время ожидания RESET увеличено до 90 с, уже открытый Caterina переиспользуется, при ошибке трей остаётся жив (можно повторить F или выйти Q), уведомления об ошибках локализованы для частых случаев; `flash.log` пишет шаги/ошибки. **Найденная причина ошибки «уведомление + закрытие»:** `scan_bootloaders()` считал исторические записи реестра Caterina (`VID_2341/PID_0036`) присутствующими и возвращал 2 старых COM-порта как два bootloader → «Multiple Leonardo bootloaders appeared». Теперь учитываются только живые `COMx` (`QueryDosDevice`); `wait_for_restart` ждёт живой порт. Проверено probe-запросом: `scan_bootloaders()` → 0 на машине с двумя историческими записями. **Второй регресс по логу пользователя:** после фильтрации `wait_for_restart` сразу принимал ещё живой COM как готовый, поэтому AVRDUDE запускался через 0.46 с после просьбы о втором RESET и падал с code 1 (`programming=true`). Исправлено: `wait_for_restart` снова требует исчезновение bootloader → его появление после RESET (опрос 50 мс); добавлены записи `waiting for restart (RESET #2)` / `bootloader reopened after RESET #2` / `run_avrdude` в `flash.log`.
> - **Трей-клики:** callback обрабатывается в `WndProc` (а не только через `PeekMessage`), потому что Shell может доставлять его синхронно; меню открывается после диспатча сообщений. **Прошивка из трея:** вместо консольного `run_wizard` вызывается `run_wizard_tray` — прогресс через balloon-уведомления, физический RESET дважды, встроенный AVRDUDE, проверки board-id/бэкапа/после записи те же; трей-иконка остаётся живой на время мастера, затем приложение закрывается с уведомлением. `--flash` из терминала по-прежнему запускает текстовый мастер.
> - F-04: **закрыт**. Прошивка поднимает `trgIntervalMs` до worst-case lifecycle (`clkDelayMax-1 + clkHoldMax-1 + 25 мс cooldown`), `jitteredInterval()` не опускается ниже этого floor; `requestClick()` при отказе увеличивает `trgBlocked` (STATS[27..28]), принятые запросы — `trgClicks` (STATS[25..26]); в tooltip/статусе выводятся «принято / отклонено». Валидатор предупреждает с тем же lifecycle. TTL<150 мс — отдельное предупреждение. Тесты протокола и сборка прошивки в `spoof` — OK; на железе не проверялось.
> - `FramePacer` + `CaptureMonitor` подключены к `runner`: 30 Hz passive/dry-run, 16-read relief, retry/backoff, health-счётчики, p50/p95/p99 в `measurements`; `grab_into` переиспользует BGRA-буфер; `mac40`/padding не аллоцируют `Vec`.
> - Waitable-timer высокого разрешения (per-thread), QPC/Instant-тайминги; watchdog: 2 с без heartbeat → отдельный поток шлёт CMD_TRIGGER_STOP, цикл выходит с ошибкой (время открытого трей-меню исключено); Ctrl+C/Break, закрытие консоли, logoff/shutdown → штатный STOP.
> - Reconnect auto-resume: после переподключения плата сначала разоружается/проверяется `gate_held`, армируется только при наблюдаемом отпущенном гейте; повторные попытки с шагом 0.25 с.
> - Приватность: отчёты/логи редактируют ключи и абсолютные пути, все строки санитизируются; DPAPI-буферы затираются volatile-zero; `config.json`, `.bak`, логи, restore-point index и support bundle получают DACL только текущего пользователя.
> - Подпись: Ed25519 manifest (pinned key `pupue-release-1`) проверяется до SHA-256; старые self-signed манифесты отклоняются. `scripts/package_release.mjs` собирает dist и подписывает. См. [RELEASE-SECURITY.md](RELEASE-SECURITY.md).
> - Safe I/O: лимиты размера, reparse/hardlink-проверки, `simple_name`, canonical-under-root для config/манифестов/bundle/backup/restore point; fuzz-устойчивость покрыта существующими тестами парсинга (отдельный фаззер не добавлен).
> - `--selftest --deep` (DPAPI round-trip, подпись релиза, bundle), `--doctor --json`, `--support-bundle` (папка с очищенными doctor/config/session/логами; проверено: нет путей/ключей), `BundleStatus` (verified/missing/invalid) и preflight `--flash`. **Firmware bundle вшит в exe** (`assets/firmware_update`, 5 ассетов + manifest schema 2, protocol 5/firmware 7, SHA-256 `35edbc5790e06d6f8f581602b6c296e7f97eb5cc642c1589889a1fbbf5588d56`) и распаковывается в `%LOCALAPPDATA%\Pupue\firmware_update`; внешняя папка `dist/firmware_update` больше не нужна. `selftest --deep` → `Firmware bundle: OK`, `Flash: available`, `--usb-info` → verified.
>
> **Проверка на финале (после tray flash):** `cargo fmt --check` OK; `cargo check --all-targets` — 0 ошибок; `cargo test --all-targets` — **218 модульных + 5 CLI = 223**, 0 failed; `cargo clippy --all-targets` — 34 style-предупреждения в lib (0 ошибок); release `--selftest --deep` — OK (последний: DPAPI OK, «Release manifest: OK», `Firmware bundle: OK`, `Flash: available`); `--check-update dist` → current; `--doctor --json` → `ok=true`, 15 строк; `--dry-run --seconds 1` → 30 кадров, 0 ошибок; `--usb-info` → verified; `--licenses` → exit 0. Реальный флэш и клик по трей-иконке после финальной правки не проверялись (тестирует пользователь); до этого трей-меню закрывалось с exit 0 при доступном foreground. release `--selftest --deep`: DPAPI OK, «Release manifest: OK (Ed25519 signature + SHA-256)», `Firmware bundle: OK (verified manifest and asset hashes)`, `Flash: available`, selftest OK; `--check-update dist` → current; `--dry-run --seconds 2` → 60 кадров, 0 ошибок, ~30 FPS, p50/p95/p99; `pupue.exe --dry-run` без seconds — резидентно в трее; симуляция «чистого ПК» (один exe в пустой папке + пустой `PUPUE_DATA_DIR`) — `--selftest --deep` OK, вшитый bundle и дефолтный конфиг развёрнуты в AppData; `--doctor --json` валиден; support bundle проверен на утечки. **Трей-меню проверено end-to-end:** Win32 callback открыл меню, пункт «Закрыть Pupue (STOP и выход)» выбран реальным кликом мыши — процесс завершился с кодом 0 (плюс `--seconds`/headless и прежние board-сессии). Прошивка: `pio run -e spoof` — 28068/28672 flash (97.9%), RAM 1109/2560; stage-сборка для bundle — 27846/28672 flash, RAM 1125/2560 (826 B flash reserve), `scripts/stage_firmware_update.py`; C++ safety-harness из legacy-архива **не запускался** (устарел), реальный флэш/железо не проверялись.
>
> **Успешная прошивка пользователя (16:24:44):** лог `run_avrdude returned ok` → `verify_restart ok` → `result ok port=COM11`. Живой probe платы: handshake OK, proto 5, firmware 7, build 26969, key_match true; selftest: `ee_version=3`, `eeprom_ok=true`, `flash_bytes=27846`, `static_ram_bytes=1125` (совпадает со staged bundle), `usb_ready/rawhid/mouse_ready=true`, `eeprom_fault=false`; stats: `pause_pct=0`, `trigger_interval_ms=150`, `eeprom_source=1` (старая v1-политика, миграция в v3 произойдёт при сохранении политики). `board_id=None` — плата не регистрировалась (`--register-board` опционально). Бэкап перед прошивкой: `leonardo-20261223-162437-8b97347a.pupue-fw.json`.
>
> **Что осталось:** полный журнал/health/trend/графики и расширенный редактор настроек (сейчас через `config.json`); Authenticode (PE всё ещё unsigned, Ed25519 защищает манифест/файлы); debug-окружение PlatformIO не влезает во flash (29060/28672 — production `spoof` и stage-bundle собираются); реальный флэш новой прошивки, аппаратный soak/бенчмарки и C++ safety-harness; Python `tools/` (кроме добавленного stage-скрипта); legacy-`TerminalPanel::open` используется только тестами, не рантаймом. Firmware bundle вшит в exe; `--flash` доступен, но не запускался.

## Итог

Хостовая часть перенесена на Rust и собирается как один нативный exe. Прошивка `firmware/` (C++/PlatformIO, ATmega32U4) оставлена без изменений: это отдельный микроконтроллерный проект с бинарным контрактом protocol v5/firmware v7; её переписывание на Rust не входило в безопасный объём работы и не проверялось бы на железе. Старый Python-хост и его тесты лежат в `legacy/python-3.1.11.zip` и не используются сборкой.

Проверенные числа на предыдущем этапе: **206 модульных + 5 CLI-интеграционных тестов = 211**, 0 failed; актуальные — 218 + 5 = 223, см. обновление выше. `cargo check` без предупреждений; release-сборка и `--selftest` проходят (firmware-бандл в source/dist отсутствует, поэтому проверка комплекта честно пишет `unavailable`).

## Матрица переноса

| Python | Rust | Состояние |
|---|---|---|
| `core/codec.py` | `src/codec.rs` | Полный v5: все команды, MAC/nonce/seq, парсеры PONG/STATS/DIAG/SELFTEST, golden-векторы |
| `core/config.py`, `integrity.py`, `profile_secrets.py` | `config.rs`, `integrity.rs`, `profile_secrets.rs` | Полный: defaults/validate/save/атомарная запись/печати v2-v4/DPAPI/ConfigWatch; + исправление F-01 |
| `paths.py` | `paths.rs` | Полный для native source/release; без PyInstaller `_MEIPASS` |
| `profile_history.py`, `profiles/` | `profile_history.rs`, `profiles.rs`, `profiles_transfer.rs` | Presets, история 20 ревизий, snapshot/conflicts, portable export/import (библиотека; UI-меню не подключено) |
| `detect.py` | `detect.rs` | Полный; строгие границы, тесты |
| `screen.py` | `screen.rs` | GDI BitBlt вместо mss; мониторы, зона, CaptureEnvironment; DPI awareness v2 первым (F-06) |
| `hidlink.py`, `winusb.py`, `image_info.py` | `hidlink.rs`, `win_hid.rs`, `winusb.rs`, `image_info.rs` | Полный протокол/перечисление/открытие/диагностика/метаданные; Win32 HID без native-зависимости |
| `hotkeys.py`, `wintimer.py`, `runtime/priority.py` | `hotkeys.rs`, `wintimer.rs`, `priority.rs` | Полный; тесты |
| `simple.py` | `simple.rs` + `runner.rs` | Чистая политика перенесена 1:1; I/O-цикл написан заново и компактнее: armed/pause/gate/STOP/reconnect/TTL/отчёты/настройки. Не все тонкие ветки оригинала (CaptureMonitor/FramePacer/watchdog/полный auto-resume) подключены |
| `runtime/capture.py`, `pacing.py`, `trend.py` | `capture.rs`, `pacing.rs`, `trend.rs` | Модули портированы и покрыты тестами (16-read relief, retry/backoff, histogram/rollup), но `runner.rs` использует упрощённый start-based интервал и не подключает их целиком |
| `runtime/journal.py`, `health.py`, `performance.py` | `journal.rs`, `health.rs`, `performance.rs` | Упрощённые: агрегатный журнал сессий + show/replay, health-счётчики, process sampler (Windows API). Нет полного 90-секундного ring/rollup и ресурсных графиков |
| `diagnostics.py` | `diagnostics.rs` | Портируемое ядро + comparison/trends/conditions/rows/save/read; CLI `--compare-reports`, `--report-trends`; сохранение из TUI использует компактный snapshot |
| `power_diagnostics.py` | `power_diagnostics.rs` | CSV-валидация, покрытие/периоды, compare, record_health — портированы, тесты |
| `mouse_bench.py`, `mouse_check.py`, `hardware_lab.py` | одноимённые модули | Портируемые алгоритмы Raw Input/агрегации/состояний/Lab; тесты; реальные аппаратные прогоны не выполнялись |
| `firmware_update.py` | `firmware_update.rs` | Manifest SHA/asset SHA, Intel HEX, backups, board-id, wizard и register_board; форматные тесты есть, железо/AVRDUDE — нет |
| `release.py`, `recovery.py`, `restore_point.py`, `doctor.py` | одноимённые модули | Release hashes + archive restore; repair/remember у protection; inventory; restore points с DPAPI-индексом; doctor. Проверка подписи через PowerShell/сертификат не переносилась |
| `logger.py` | `logger.rs` | Ротация файла (1 МиБ, 2 копии), plain/JSON; подключён к логу рантайма |
| `terminal_panel.py`, `ui/*` | `terminal_panel.rs`, `ui/mod.rs` (+`ru_data.rs`), `runner.rs` | **Упрощено**: компактная панель вместо анимированного dashboard. Нет shimmer/палитр-страниц, полного редактора/профилей, графиков/ресурсов, mouse-view. Основные действия и настройки доступны |
| `console_input.py`, `gate_settings.py` | `console_input.rs`, `gate_settings.rs` | Минимальные helper'ы; ввод клавиш идёт через crossterm, гейт циклически меняется по G/в настройках, а не отдельным редактором |
| `pupue.py` | `main.rs`, `cli.rs` | Все флаги argparse представлены; dispatch проверен smoke-тестами; часть команд упрощена (см. ниже) |
| `tests/`, `tools/` | `legacy/python-3.1.11.zip`, `tests/cli.rs` + inline-тесты | Python-набор и build/release-скрипты не портированы; заменены 211 Rust-тестами. `tools/soak_test.py`, `manage_releases.py`, `build_exe.py`, `check_firmware.py` остались только в архиве |
| `firmware/` | без изменений | C++/PlatformIO; `leonardo_variant.py` — часть сборочного toolchain PlatformIO |

## Проверено фактически

- `cargo test --all-targets` (default parallel): 206 unit + 5 integration — pass.
- `cargo check`, `cargo fmt --check` — без ошибок/предупреждений; `cargo clippy --all-targets` — 36 style-предупреждений, 0 ошибок (не блокируют).
- `pupue.exe --version`, `--help`: ок; `--selftest`: OK на корневом sealed-профиле и на временном sealed-профиле; tampered seal → exit 1, файл не меняется (интеграционный тест).
- `--dry-run --seconds 1` (из корня): `PUPUE_CAPTURE` 121 кадр, 0 ошибок, `ok:true`, GDI; `--dry-run --seconds 2` — 215 кадров.
- Обычный запуск `--seconds 2` на подключённой в этой сессии плате: exit 0, 215 кадров, плата получила политику и STOP при завершении.
- `--doctor`, `--profile-history`, `--profile-diff REV`, `--history`, `--replay latest`, `--recovery`, `--list-points`, `--check-update`, `--usb-info`, `--licenses` — smoke-проверены.
- `--compare-reports` на отсутствующих файлах — exit 1 с сообщением; нормальные отчёты покрыты модульными тестами diagnostics.
- `--inspect-point` старого restore point 3.1.11 падает так же, как оригинал (модели AI и допустимые имена файлов изменились); новые точки создаются только при наличии проверенного release-манифеста и DPAPI-профиля.

## Осознанные отличия/ограничения

1. **Компактный TUI.** Нет анимаций, палитр, полноценных страниц dashboard/editor/commands/instruments/monitor/resources и mouse-наблюдения. Их функции частично закрыты CLI (`--mouse-check`, `--mouse-test`, `--hardware-lab`, `--profile-history` и т.д.) и настройками `S`.
2. **Capture/pacing.** `runner` использует простой start-based интервал и sleep(poll_ms), а не `FramePacer`/`CaptureMonitor`; при 144 FPS фактически ~107–120. Модули с точной логикой есть и протестированы — остаётся подключить.
3. **Журнал/health/trend** не дают полного набора 90-секундной истории и автоматических сводок оригинала; `--history` показывает новые агрегаты и умеет читать старые session-файлы (краткая строка для старых может быть пустой).
4. **Подписанный релиз/обновления.** `release::verify_release` проверяет manifest и SHA-256, но не подпись Authenticode (в Python это делал PowerShell + локальный сертификат). `--check-update`, `--rollback-app` работают по хешам/архивам, но production-подпись не воспроизведена. `restore_point::create` требует release-манифест и firmware bundle.
5. **Firmware bundle** отсутствует в исходном дереве и в новом `dist/` (старые `build/firmware_update` gitignored/отсутствуют). Поэтому `--flash` в source/dist без комплекта недоступен; `--usb-info`/`--licenses` дают source-fallback без проверки комплекта, `--selftest` пишет `Firmware bundle: unavailable`, не считая это ошибкой комплектации профиля.
6. **Железо:** реальные `--hardware-lab`, mouse-bench/check/test, `--flash`, `--rollback-firmware`, `--register-board` в этой сессии не прогонялись (кроме PING/STATS/armed на 2 с). Прошивка и C++ safety harness — вне проверки; сборщик C++ на PATH отсутствовал.
7. **Python-tooling** (`tools/*.py`, `tests/`, `firmware/leonardo_variant.py`) не переписан; `tests/` и `tools/` — в zip-архиве. `firmware/flash.ps1`/PowerShell-скрипты оставлены как инструменты прошивки.

## Что уже исправлено по аудиту (F-01..F-08/A-01..A-07)

- **F-01** — да: `Config.protected` хранит режим DPAPI независимо от предыдущего файла; регрессионный тест `protected_mode_survives_corrupt_primary_fallback`.
- **F-02** — да: после `grab()` PC-гейт перечитывается до `trigger_state(True)`.
- **F-06** — да: `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` первым, старые API только fallback.
- **A-02** — да: fallback лога идёт в `%LOCALAPPDATA%\Pupue`, не в bundle.
- **F-07** — частично: Rust-тесты герметичны; source `--usb-info`/`--licenses` работают; bundle-фикстура для `--flash`/`selftest` не добавлена.
- **F-03, F-04, F-05, F-08, A-01, A-03, A-05, A-06, A-07** — не исправлялись (прошивка/тонкие тайминги/подпись); вынесены в приоритетный план `IMPROVEMENTS.md`.

## Что стоит сделать следующими шагами

1. Подключить `FramePacer`/`CaptureMonitor`/`retry/backoff` в `runner` и достичь 240 FPS; добавить тест виртуального времени для `runner`.
2. Вернуть важные экраны TUI: mouse-view, профили/историю, редактор цвета/бинд-гейта, ресурсы/графики (data-слои уже есть).
3. Исправить F-03 (refresh <= TTL/3), F-04 (нижняя граница hold-интервала), F-08 (unpin), A-01 (nonce только после PONG), F-05/EEPROM v3 — в прошивке + клиенте + golden-векторах.
4. Завершить восстановление подписи релизов/Authenticode и собрать firmware bundle; сделать `--flash` и restore-point create проверяемыми на чистой машине.
5. Перенести `tools/`/`tests`-обвязку (или заменить xtask) и добавить CI с MSVC, clippy, mixed-DPI и hardware smoke.
