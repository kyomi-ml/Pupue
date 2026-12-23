# Архитектура Rust-порта Pupue 4.0.0

## Поток данных

```text
CLI (cli.rs + main.rs)
  ├─ offline: diagnostics / power / profiles / reports / recovery / doctor
  └─ runtime (runner.rs)
       ├─ Config (config.rs) ── seal (integrity.rs) ── DPAPI (profile_secrets.rs)
       ├─ ScreenCapture GDI (screen.rs) → Frame BGRA → Detector (detect.rs)
       ├─ policy: SessionState / GatePolicy / ColorTracker (simple.rs)
       ├─ RawHidLink (hidlink.rs) → win_hid.rs → Win32 HID
       │     protocol v5 Codec (codec.rs), sequence/nonce/MAC
       ├─ hotkeys.rs + CaptureEnvironment + wintimer.rs + priority.rs
       ├─ logger.rs (опциональный файл) + journal.rs (сессии)
       ├─ tray.rs (Win32-трей) / terminal_panel.rs (трей/headless; legacy TUI — только тесты)
       └─ diagnostics.rs (отчёты) / StallWatchdog (фоновый поток)
```

Владелец HID, захвата, состояния сессии и трей-цикла — один поток `runner::Runner`; отдельный фоновый `StallWatchdog` только читает heartbeat и при зависании шлёт STOP через `Arc<RawHidLink>`. Это исключает гонки `nonce/seq/armed` между потоками; `RawHidLink` дополнительно сериализует доступ к handle своим mutex. `screen::CaptureEnvironment` отслеживает сон/смену раскладки; `wintimer` просит 1 мс разрешение таймера; `priority` повышает класс только на время armed и всегда восстанавливает.

## Модули

| Слой | Файлы | Назначение |
|---|---|---|
| Протокол | `codec.rs` | v5: frame/MAC/nonce, PING/PONG, все команды, парсеры PONG/STATS/DIAG/SELFTEST |
| Конфиг | `config.rs`, `integrity.rs`, `profile_secrets.rs`, `profiles.rs`, `profile_history.rs`, `profiles_transfer.rs`, `paths.rs` | загрузка/валидация/атомарная запись, v2/v3/v4 печати, DPAPI, presets, ревизии, portable settings, пути |
| Детектор/захват | `detect.rs`, `screen.rs` | строгая RGB-семантика; GDI BitBlt, EnumDisplayMonitors, DPI aware v2, CaptureEnvironment |
| HID | `win_hid.rs`, `hidlink.rs` | SetupAPI/HID enumeration, overlapped read/write с таймаутами, handshake, stats, gate, STOP, selftest, diag, reconnect |
| Ввод/таймеры | `hotkeys.rs`, `console_input.rs`, `wintimer.rs`, `priority.rs` | GetAsyncKeyState, фокус консоли, 1 мс таймер, HIGH_PRIORITY_CLASS только для armed |
| Политика | `simple.rs`, `runner.rs` | чистые переходы armed/pause/gate/TTL + I/O-цикл, настройки, справка, диагностика, отчёты |
| Интерфейс | `tray.rs`, `terminal_panel.rs`, `ui/mod.rs`, `ui/ru_data.rs` | Win32-трей (иконка, меню, balloon); `terminal_panel.rs` — трей/headless-оболочка; компактная VT-панель и русский словарь — legacy, рантаймом не открываются |
| Диагностика | `diagnostics.rs`, `power_diagnostics.rs`, `journal.rs`, `doctor.rs`, `health.rs`, `performance.rs`, `trend.rs`, `capture.rs`, `pacing.rs`, `logger.rs` | статистика/отчёты/сравнение/тренды, CSV power, журнал сессий, health/performance, room for graphs |
| Бенчмарки | `mouse_bench.rs`, `mouse_check.rs`, `hardware_lab.rs` | Raw Input direct, board counters, пассивные проверки кнопок/колеса, Hardware Lab |
| Прошивка/возврат | `winusb.rs`, `image_info.rs`, `firmware_update.rs`, `release.rs`, `restore_point.rs`, `recovery.rs` | USB identity/INF, manifest/HEX/backups, AVRDUDE/Caterina wizard, release hashes, restore points, repair |

## Инварианты безопасности в рантайме

1. **Никакого положительного состояния без права его отправить.** `report_decision(dry_run, armed, present, resume_pending, …)` возвращает `None` для dry-run/не armed/ожидания resume; PC-гейт проверяется и до захвата, и после него перед отправкой `True`, поэтому отпущенная во время `grab()` клавиша не даёт ложный `True` (исправление F-02 оригинального аудита).
2. **STOP и disarm.** `confirm_stop` отправляет `CMD_TRIGGER_STOP` и ждёт свежий idle STATS дважды. Пауза, смена раскладки, выход подтверждают STOP. После потери связи авто-возврат разрешён только для `board disconnected`/`board state write failed`; после ручной паузы/смены экрана он не включается. После переподключения без auto-resume плата остаётся разоружённой.
3. **TTL/refresh.** `trigger_ttl_ms` ограничен 50..5000 мс; положительное состояние переотправляется каждые `min(max(20ms, ttl/3), ttl/2)` (F-03 исправлен: для TTL 50 мс окно 20 мс), false отправляется один раз на смену и при выключенном триггере/гейте.
4. **STOP перед сменой политики.** Политика отправляется только после handshake и подтверждённого STOP; при ошибке записи ссылка закрывается, а сессия переводится в безопасное состояние.
5. **DPAPI-режим принадлежит загруженному профилю.** `Config.protected` восстанавливается из primary/backup и сохраняется даже если primary повреждён (F-01); регрессионный тест `protected_mode_survives_corrupt_primary_fallback` это проверяет.
6. **Один владелец состояния.** Счётчик seq, nonce, armed, гейт и tracker меняются в одном потоке/под одним lock; фоновые потоки не трогают HID.

## Совместимость форматов

- **Protocol v5 / firmware v7:** golden-векторы в `codec::tests` (mix32, key fingerprint, tag24, mac40, click seq0/seq7) получены из Python 3.1.11 и совпадают байт-в-байт. Это контракт с `firmware/src/main.cpp`; менять его без прошивки нельзя.
- **Печать профиля:** `integrity.rs` реализует Python `json.dumps(sort_keys=True)` (пробелы после `:` и `,`, `ensure_ascii=True`, `null` для отсутствующих), legacy-repr-дайджест и HMAC-SHA256; `config::tests` проверяет golden: `digest=931784…72c8`, `v4:cd36ca8d…2a65`. `target_process` и `max_frame_age_ms` сохранены в списках, иначе старые печати ломаются.
- **Конфиг:** `validate` повторяет приведения/диапазоны/предупреждения, включая `dry_run` invalid→True, до 40 кликов/с, своп шумовых интервалов и `delay_max > delay_min` после clamp. Запись — тот же mutex `Global\pupue-config-<sha256>` и atomic replace с `.bak`/историей.
- **Отчёты/CSV/бэкапы:** JSON-схемы сохраняются; бэкап прошивки — Python-совместимый `json.dumps(sort_keys=True)` с SHA-256; Intel HEX валидируется и дополняется 0xFF до 0x7000.
- **Пути:** debug/`cargo run` — sidecar в корне репозитория; release — только `%LOCALAPPDATA%\Pupue\config.json` (при отсутствии создаётся из `include_bytes!(assets/default-config.json)`), exe-папка для config не используется. Логи не пишутся в эфемерный каталог (A-02).

## Гонки/потоки и цена

Основной цикл один; из собственных фоновых потоков остался `StallWatchdog` (2 с, шлёт STOP) плюс системные потоки Windows. `FramePacer`/`CaptureMonitor` встроены в цикл: пассивный/`--dry-run` захват идёт на 30 Гц, armed — с выбранной частотой до 240 FPS и load relief до 60/120 FPS при медленных чтениях; 16-read история и гистерезис — в `pacing.rs`. Замеры на этой машине: `--dry-run --seconds 2` — 60 кадров (~30 FPS), 0 ошибок; `--dry-run --seconds 1` — 30 кадров. Подробности — в [PERFORMANCE.md](../../PERFORMANCE.md).

## Использование rust-anything

Собран `rust-anything 6.3.0` (ветка/релиз из задания), выполнены `doctor` и `analyze .` на исходном Python-проекте. Анализатор честно пометил все юниты как `deferred`: циклические импорты `core/`↔`ui`↔`runtime`, два `main`, неподдерживаемые им `hid`/`mss`/`pyinstaller`, 81 из 203 экспортов нельзя провести через bridge. Поэтому автоматический bridge не применялся: выполнен нативный перенос с ручной сверкой golden-векторов/контрактов. Отчёт анализа: `rust-anything analyze`: 59 Python-файлов, 13 158 строк, 5 юнитов; результат сохранён в [rust-anything-analyze.txt](rust-anything-analyze.txt) (ниже), а `doctor` отметил отсутствие `cc`/Ruby/PHP и предложил установить Claude/Codex MCP — эти опции не нужны для сборки Rust-части.

## Как проверялось

```powershell
cargo fmt --check
cargo check
cargo test --all-targets
.\target\release\pupue.exe --selftest
.\dist\pupue.exe --usb-info
.\dist\pupue.exe --licenses
.\dist\pupue.exe --dry-run --seconds 1
.\dist\pupue.exe --doctor
```

Прошивка реально записана 23.12.2026 через COM11: бэкап, запись AVRDUDE, `verify_restart ok`; живой probe — протокол 5, firmware 7, build 26969, EEPROM v3. Аппаратные бенчмарки, soak и restore point на реальной подписи всё ещё требуют отдельного стенда. См. [PORT-STATUS.md](PORT-STATUS.md) и README.md.

## Обновление 22.12.2026: трей, runtime и защита

- `build.rs` + `assets/app.rc`/`app.ico` (из `KyoProd\icons\02-triggerbot.png`): Win32 ICON-ресурс 1 и VERSIONINFO; `tray.rs` грузит ресурс 1 (`LoadIconW(module, 1)`), fallback — стандартная иконка. `enable_dark_menus()` вызывает uxtheme ordinals 135/136 (SetPreferredAppMode ForceDark, FlushMenuThemes).
- `tray.rs` — Win32-иконка в области уведомлений (`Shell_NotifyIconW`), скрытое окно сообщений, контекстное меню (`TrackPopupMenu`), balloon-уведомления. Клики трея принимает `WndProc` (Shell может доставлять callback синхронно через `SendNotifyMessage`); `poll` диспатчит сообщения и открывает меню по сохранённому событию. `notify_global()` показывает уведомления во время блокирующего `run_wizard_tray`. `terminal_panel.rs` — оболочка: `open_tray()` (интерактивный режим по умолчанию), `open_headless()` (для `--seconds`), `open()` — legacy TUI, рантаймом не вызывается.
- **Прошивка из трея:** при `flash_requested` в tray-режиме `runner` не закрывает иконку и вызывает `firmware_update::run_wizard_tray` (без консольных запросов): stage вшитого bundle, `probe_current`, ожидание RESET (до 90 с), проверка board-id, бэкап, второй RESET, `run_avrdude`, `verify_restart`; всё с balloon-уведомлениями. Успех показывает уведомление и закрывает приложение; при ошибке трей остаётся жив — можно повторить «Прошивка Leonardo…» или выбрать «Закрыть Pupue». `--flash` из CLI по-прежнему использует консольный `run_wizard`. Уже открытый bootloader переиспользуется; шаги и ошибки пишутся в `%LOCALAPPDATA%\Pupue\flash.log`.
- Один билд `src/main.rs`: release имеет `windows_subsystem=windows`; при CLI-аргументах подключается к консоли родителя (`AttachConsole`), при pipe-выводе работает через унаследованные handles. Отдельный `pupue-tray.exe` удалён.
- Рантайм: `FramePacer` + `CaptureMonitor` встроены в цикл, `ScreenCapture::grab_into` переиспользует буфер пикселей, `Codec::mac40` и padding — без временных `Vec`. `StallWatchdog` (2 с) разделяет `Arc<RawHidLink>` и при зависании шлёт STOP; открытый трей-меню исключён из таймаута. Обработчик консоли (`console_input`) выставляет атомарный флаг shutdown.
- `privacy.rs`: рекурсивная редакция JSON/строк (ключи auth/board/serial и пути), volatile wipe временных DPAPI-буферов, нативный DACL «только текущий пользователь» через `SetEntriesInAclW`/`SetNamedSecurityInfoW`.
- `safeio.rs`: лимиты чтения, проверка обычного файла/reparse/hardlink, canonical-under-root, `simple_name`; подключён к config, release, firmware_update, restore_point.
- `release.rs`: `verify_release` → `verify_release_with_key` (Ed25519 pinned key `pupue-release-1`), канонический payload `integrity::canonical_json` без поля `signature`; подпись проверяется до SHA-256. `scripts/package_release.mjs` — сборка dist + SHA sidecar + подпись.
- `firmware_update::BundleStatus` различает verified/missing/invalid; `--selftest --deep`, `--doctor --json`, `--support-bundle` и preflight `--flash` используют его. `bundle_status().summary()` перечисляет проверенные пути.
- Прошивка: EEPROM v3 (pause byte), разделение `learnedMask`/pin-trust, удержание edge-latch через TTL, hard-clamp hold-интервала до worst-case lifecycle и refused-счётчик; сборка PlatformIO с `-flto -mcall-prologues` (28068/28672), stage-bundle — 27846/28672. `scripts/stage_firmware_update.py` собирает `assets/firmware_update` (5 ассетов + manifest) и обновляет `MANIFEST_SHA256` в `src/firmware_update.rs`; модуль `embedded.rs` вшивает ассеты в exe, `firmware_update::ensure_embedded_bundle()` распаковывает их в `%LOCALAPPDATA%\Pupue\firmware_update` при проверке/flash. `scripts/package_release.mjs` кладёт в `dist/` только `pupue.exe` + метаданные (sidecar, signed manifest, SBOM). `--selftest --deep` проверяет bundle (OK), `--flash` доступен.
