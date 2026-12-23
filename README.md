# Pupue 4.0.0 — нативный Rust-порт

Pupue — фоновое трей-приложение для Windows, которое наблюдает небольшой участок экрана (по умолчанию 5×10 px), распознаёт заданный цвет и передаёт состояние «цвет есть / цвета нет» плате Leonardo по защищённому RawHID-каналу. Кнопка-гейт, задержка, удержание, лимит частоты и TTL цвета принадлежат прошивке; при потере связи с платой захват продолжается локально.

Этот репозиторий — полный перенос **хостовой части** Pupue 3.1.11 с Python на Rust. Прошивка `firmware/` осталась на C++: это ATmega32U4 + Arduino AVR core + USB Host Shield 2.0, и её контракт (protocol v5, firmware v7, раскладка EEPROM/команд) сохранён байт-в-байт. Python-версия заморожена в [legacy/python-3.1.11.zip](legacy/python-3.1.11.zip) и не участвует в сборке, тестах или работе приложения; исходная точка — git-тег `python-3.1.11-baseline`.

## Состояние

- Ядро перенесено и покрыто тестами: протокол, конфиг и печати v2/v3/v4, DPAPI, профили и история, детектор, GDI-захват, Win32 HID, диагностика, отчёты, бенчмарки мыши, Hardware Lab, питание, прошивочные форматы, восстановление и restore point.
- `cargo test --all-targets` — **223 теста** (218 модульных + 5 CLI-интеграционных), все проходят; `cargo check --all-targets` без ошибок.
- **Один билд:** [dist/pupue.exe](dist/pupue.exe) (17,3 МБ, x64 Windows), self-contained. Внутрь вшиты дефолтный конфиг и проверенный firmware bundle; в `dist/` кроме него только метаданные (`pupue.release.json` с Ed25519-подписью, `pupue.exe.sha256`, `pupue.sbom.json`). Для друга достаточно скопировать один `pupue.exe`.
- **Интерфейс — только системный трей**: ни TUI, ни окна приложения. Контекстное меню иконки: пауза, триггер, смена гейта, диагностический отчёт, открытие `config.json`, папка отчётов, прошивка, справка, выход; состояние — в tooltip и всплывающих уведомлениях. Все остальные действия — существующие CLI-флаги.
- Подробно о переносе и осознанных отличиях: [docs/rust-port/PORT-STATUS.md](docs/rust-port/PORT-STATUS.md), [docs/rust-port/ARCHITECTURE.md](docs/rust-port/ARCHITECTURE.md).
- Независимый аудит и приоритизированные улучшения: [docs/rust-port/IMPROVEMENTS.md](docs/rust-port/IMPROVEMENTS.md).
- Исходные материалы исследования: [docs/rust-port/analysis-core.md](docs/rust-port/analysis-core.md), [analysis-runtime-ui.md](docs/rust-port/analysis-runtime-ui.md), [analysis-ops.md](docs/rust-port/analysis-ops.md).

## Быстрый старт

Нужны Windows 10/11 x64, Rust 1.85+ (проверено на 1.97.1), MSVC Build Tools и Windows SDK `rc.exe` (ресурс иконки/версии собирается `build.rs`). Обычная сборка:

```powershell
cargo build --release
.\target\release\pupue.exe --selftest
```

В этой рабочей среде `~/.cargo` указывает на недоступный junction, поэтому для сборки использовался локальный `CARGO_HOME=.cargo-home` и окружение Visual Studio 2019:

```powershell
.\scripts\cargo.ps1 build --release
.\scripts\cargo.ps1 test --all-targets
```

`scripts/cargo.ps1` сам подхватывает `vcvars64.bat` (если в PATH нет `link.exe`) и задаёт `CARGO_HOME` для этого репозитория. На обычной машине достаточно `cargo`.

Запуск:

```powershell
.\dist\pupue.exe                               # windowless: только иконка в трее
.\dist\pupue.exe --dry-run --seconds 5         # headless, без трея и TUI (консоль/pipe)
.\dist\pupue.exe --config C:\path\to\config.json --dry-run --seconds 2
.\dist\pupue.exe --selftest --deep
.\dist\pupue.exe --doctor --json
.\dist\pupue.exe --support-bundle
```

**Конфиг:** `%LOCALAPPDATA%\Pupue\config.json` — единственный рабочий профиль release-сборки; рядом с exe он больше не читается и не создаётся. Если файла нет, exe создаёт его из вшитого дефолта (`assets/default-config.json` — портируемая копия `C:\Users\signq\Desktop\Timur\builds\config.json`: те же настройки, но `auth_key_protected` заменён на штатный `0xE21D217E`, печать пересчитана; исходный DPAPI-ключ пользователя не переносится между компьютерами). Для `cargo run`/debug-сборки по-прежнему берётся `config.json` из корня репозитория. Переопределения: `--config PATH`, `PUPUE_DATA_DIR`, `PUPUE_APP_DIR`, `PUPUE_BUNDLE_DIR`, `PUPUE_FIRMWARE_BUNDLE`. Firmware bundle при первом обращении распаковывается в `%LOCALAPPDATA%\Pupue\firmware_update`.

## Что умеет Rust-приложение

- Захват области через GDI BitBlt (физические пиксели, per-monitor DPI aware v2 сначала, старые API только как fallback), выбор монитора, смещение и размер зоны, переоткрытие после сна/смены раскладки.
- Детектор с точной семантикой оригинала: строгие неравенства по каналам, `tol=max(1,tolerance)`, достаточно одного пикселя; отношение показывается только как информация.
- RawHID protocol v5: `PING/PONG`, 40-битный MAC, nonce, последовательности, POLICY/TRIGGER/STOP, статистика, selftest, диагностические сэмплы, шум, повторное подключение.
- Безопасная политика: положительное состояние не отправляется без armed/trigger_on/гейта; PC-клавиатурный гейт перепроверяется после захвата перед отправкой; при смене раскладки/паузе подтверждается STOP; после обрыва авто-возврат разрешён только для двух причин; при переподключении без auto-resume плата остаётся разоружённой.
- **Только системный трей** (Win32 Shell_NotifyIconW + скрытое окно сообщений): иконка приложения (та же, что в Проводнике — PNG `KyoProd\icons\02-triggerbot.png` → `assets/app.ico` → Win32 ICON-ресурс 1 + версия файла), tooltip со статусом, тёмное контекстное меню (uxtheme SetPreferredAppMode ForceDark), balloon-уведомления об ошибках/отчётах. Ни TUI, ни окна приложения. Release-сборка собрана как `windows_subsystem=windows`, поэтому при обычном запуске консоли нет вовсе. Если exe запущен с CLI-аргументами из терминала, он подключается к консоли родителя и печатает как обычно; при перенаправленном stdout/pipe вывод работает без консоли.
- Трей-меню: пауза/продолжить, триггер вкл/выкл, следующая кнопка-гейт, диагностический отчёт, открыть `config.json`, открыть папку отчётов, мастер прошивки (только при проверенном bundle), состояние, справка, выход. **Прошивка из трея идёт без консоли:** после выбора пункта иконка остаётся, приходят balloon-инструкции, мастер ждёт физический RESET до 90 с и реально дожидается второго RESET (исчезновение и повторное появление Caterina) перед запуском AVRDUDE, пишет через вшитый AVRDUDE, проверяет плату. Если плата уже в bootloader — повторный RESET не требуется; исторические (неподключённые) записи Caterina в реестре игнорируются. При ошибке приложение **не закрывается:** уведомление остаётся, иконка жива; в меню можно повторить «Прошивка Leonardo…» или выбрать «Закрыть Pupue». Ход прошивки пишется в `%LOCALAPPDATA%\Pupue\flash.log`. Успех показывает уведомление и закрывает приложение. Настройки вне меню редактируются в `config.json` и подхватываются после перезапуска.
- Диагностика и отчёты TXT+JSON, сравнение отчётов, тренды, power compare, Hardware Lab, mouse bench (direct/board), mouse check/test, direct button test, профили/история, recovery, restore points.
- DPAPI-защита `auth_key` и сохранение режима защиты при аварийном fallback на `.bak`; `--protect-profile`, `--seal-config`.
- Точный контур захвата: `FramePacer` (16-read relief) и `CaptureMonitor` (30 Hz passive/background, счётчики, backoff переоткрытия) подключены к рантайму; горячий путь переиспользует BGRA-буфер и не аллоцирует временные `Vec` в MAC/хешировании кадров.
- Watchdog цикла: если главный цикл не отмечается 2 с, отдельный поток шлёт CMD_TRIGGER_STOP; после возврата контроля цикл штатно выходит с ошибкой. Время открытого трей-меню не считается зависанием. Обработаны Ctrl+C/Break, закрытие консоли, logoff/shutdown.
- Авто-возврат после переподключения ждёт наблюдаемого отпускания гейта и повторяет попытки с шагом 0.25 с, а не армирует плату сразу.
- Приватность: отчёты и логи редактируют пути/ключи, DPAPI-буферы затираются, `config.json`, `.bak`, логи, restore-point index и support-bundle получают DACL только текущего пользователя.
- Подписанный релиз: Ed25519-подпись манифеста с зашитым публичным ключом (см. [RELEASE-SECURITY.md](docs/rust-port/RELEASE-SECURITY.md)), CycloneDX SBOM из `Cargo.lock` (`dist/pupue.sbom.json`), проверка подписи до хешей; безопасное чтение манифестов/бэкапов/restore points с лимитами размера, проверкой reparse/hardlink и simple-name.
- `--selftest --deep` (DPAPI round-trip, подпись релиза, bundle), `--doctor --json`, `--support-bundle` (санитизированная папка без ключей и абсолютных путей), `BundleStatus` (verified/missing/invalid) и preflight-проверка `--flash`. Проверенный по SHA-256 комплект прошивки вшит в exe и распаковывается в `%LOCALAPPDATA%\Pupue\firmware_update`, поэтому `--flash` доступен и на «чистой» машине (сам флэш не выполнялся).
- Отдельный блок «Улучшения» ниже в этом файле.

## CLI

```text
pupue.exe --selftest [--deep] | --dry-run --seconds N | --config PATH | --stock
pupue.exe --doctor [--json] | --support-bundle | --history | --replay [SESSION] | --recovery
pupue.exe --compare-reports BEFORE AFTER | --report-trends [REPORT...]
pupue.exe --power-compare VOLTAGE_CSV HEALTH_CSV
pupue.exe --hardware-lab [--voltage CSV] [--seconds N]
pupue.exe --mouse-bench direct --mouse-device N | --mouse-bench board | --list-mice
pupue.exe --compare-mouse-bench DIRECT BOARD | --mouse-check | --mouse-test
pupue.exe --mouse-buttons-direct [--mouse-device N]
pupue.exe --record-board-health CSV [--seconds N]
pupue.exe --usb-info | --licenses | --flash | --rollback-firmware BACKUP
pupue.exe --register-board
pupue.exe --profile-history | --profile-diff REV | --restore-profile REV
pupue.exe --seal-config | --protect-profile | --repair-profile
pupue.exe --create-point | --list-points | --inspect-point ID | --restore-point ID NEW_FOLDER
pupue.exe --check-update [SOURCE] | --rollback-app VERSION NEW_FOLDER
```

`--flash` из терминала запускает обычный текстовый мастер; выбор «Прошивка Leonardo…» из трея использует тот же набор проверок, но без приглашений в консоли (прогресс — balloon-уведомления, действия — RESET на плате). `--version`, `--help` и взаимоисключающие флаги соответствуют исходному argparse-интерфейсу. `--report-trends` без аргументов берёт последние 20 отчётов. `--check-update` без аргумента проверяет `updates/` рядом с приложением.

## Совместимость профилей и протокола

- `config.json` schema 1 читается с теми же значениями по умолчанию, диапазонами, предупреждениями и сохранением неизвестных/устаревших ключей.
- Печати v2/v3/v4 и старый неподписанный дайджест проверяются с точным Python-совместимым JSON (`sort_keys=True`, `ensure_ascii=True`, пробелы по умолчанию). Golden-векторы из 3.1.11 проходят; печать корневого `config.json` проверяется в `--selftest`.
- `auth_key_protected` (DPAPI, user scope, UI forbidden) читается и сохраняется; конфликт `auth_key` + `auth_key_protected` отклоняется. При повреждённом primary и защищённом `.bak` режим DPAPI не теряется при следующем `save`.
- История профиля (до 20 ревизий), presets, portable transfer и restore points сохраняют прежние имена/лимиты; операции записи идут через именованный mutex профиля и атомарную замену с `.bak`.
- Команды/раскладка protocol v5 и firmware v7 не менялись. `--stock` подставляет 0x2341:0x8036 и stock-key 0x5EED1234.

## Архитектура в двух словах

`src/` — одна библиотека `pupue` и тонкий `main.rs`. Чистые модули (codec, config, integrity, detect, diagnostics, trend, profiles, power_diagnostics, firmware-форматы, release) не зависят от состояния UI; Windows-адаптеры (screen, win_hid, hidlink, hotkeys, priority, wintimer, console_input, tray) инкапсулируют Win32; `runner.rs` — единственный владелец HID/захвата/сессии, `tray.rs`/`terminal_panel.rs` — трей- и headless-оболочки. Подробнее — [docs/rust-port/ARCHITECTURE.md](docs/rust-port/ARCHITECTURE.md).

## Что изменилось относительно Python и что осталось

Интерфейс осознанно изменён по запросу: **TUI удалён из интерактивного рантайма**, остался только трей. Legacy-класс `TerminalPanel::open` сохранён лишь для библиотечных тестов и рантаймом не вызывается. Полноценный редактор настроек/палитр/графиков заменён трей-меню + редактированием `config.json`. Оригинальные Python-инструменты (`tools/`) не портированы.

Закрыты выбранные пункты аудита: F-03 (безопасное окно refresh ≤ TTL/2 + удержание edge-latch в прошивке на Continuous-цвете), F-04 (прошивка жёстко поднимает hold-интервал до полного worst-case click lifecycle: delay max + hold max + 25 мс cooldown, включая jitter; отказы requestClick считаются в `trigger_blocked`, принятые — в `trigger_clicks`; предупреждение клиента считает тот же lifecycle), F-05 (EEPROM v3 с pause% и миграцией v1/v2), F-08 (unpin снимает pin-trust), A-01 (nonce коммитится только после PONG). Подпись релиза теперь Ed25519 вместо непроверяемого self-signed; старые self-signed манифесты отклоняются.

Остаётся: полный паритет journal/health/trend и расширенный редактор настроек (сейчас через `config.json`), Authenticode для PE, аппаратные soak-прогоны/реальный флэш и CI. Firmware bundle теперь вшит в exe и доступен для `--flash`; `pupue-tray.exe` как отдельный билд удалён. Подробности — [PORT-STATUS.md](docs/rust-port/PORT-STATUS.md) и [IMPROVEMENTS.md](docs/rust-port/IMPROVEMENTS.md).

## Тесты и проверки

```powershell
cargo test --all-targets                 # 223 теста: 218 модульных + 5 CLI
cargo fmt --check
cargo check --all-targets
.\dist\pupue.exe --selftest --deep     # DPAPI + Ed25519-манифест + bundle status
.\dist\pupue.exe --doctor --json
.\dist\pupue.exe --dry-run --seconds 2 # PUPUE_CAPTURE JSON, ~30 Hz passive
.\dist\pupue.exe --dry-run             # только трей (процесс остаётся резидентным)
```

Кэши сборки (`target/`, `.cargo-home/`, `firmware/.pio/`), staging `build/` и старый `legacy/dist-3.1.11/` удалены; готовый `dist/` самодостаточен. При пересборке Cargo/PlatformIO заново скачают зависимости (нужна сеть).

Прошивка на плате проверена 23.12.2026: мастер завершил запись (COM11), `verify_restart ok`; живой probe: proto 5, firmware 7, build 26969, `ee_version=3`, `eeprom_ok=true`, flash 27846 Б / RAM 1125 Б, `key_match=true`. `board_id` не зарегистрирован (опционально `--register-board`).

Проверено в этой среде: 218 модульных + 5 интеграционных тестов проходят; `cargo check` без ошибок; release `--selftest --deep` — OK (DPAPI round-trip OK, Ed25519-подпись + SHA-256 OK, `Firmware bundle: OK (verified manifest and asset hashes)`, `Flash: available`), конфиг берётся из `%LOCALAPPDATA%\Pupue\config.json`; `--check-update dist` — current; `--doctor --json` — валидный JSON; `--support-bundle` — создан и проверен на отсутствие путей/ключей; `--dry-run --seconds 2` — 60 кадров, 0 ошибок, ~30 FPS (пассивный cadence), p50/p95/p99 в `measurements`; **симуляция «чистого ПК»:** один `pupue.exe` в пустой папке + пустой `PUPUE_DATA_DIR` → он сам создал `config.json` из вшитого дефолта (зона 5×8, `capture_fps=75`), распаковал вшитый firmware bundle, прошёл `--selftest --deep`, `--usb-info` и `--dry-run`, а трей-меню закрыло процесс с кодом 0. В обычном `dist\pupue.exe --dry-run` трей-меню открыто через Win32 callback, пункт «Закрыть Pupue (STOP и выход)» выбран реальным кликом мыши — exit 0. Аппаратные бенчмарки, реальный флэш и restore point на реальной подписи не перепроверялись. Прошивка: `pio run -e spoof` — 28068/28672 flash (97.9%), RAM 1109/2560; stage-сборка `scripts/stage_firmware_update.py` — 27846/28672 flash, RAM 1125/2560, 826 B flash reserve; manifest SHA-256 `35edbc57…` вшит и проверяется из `assets/firmware_update`.

Финальные SHA-256 и подпись — в `dist/pupue.release.json`; текст подписи/ключ и порядок ротации — в [RELEASE-SECURITY.md](docs/rust-port/RELEASE-SECURITY.md).

## Лицензии и исторические заметки

Уведомления AVRDUDE/сторонних компонентов: `dist\pupue.exe --licenses` (вшиты в exe вместе с firmware bundle). Старые заметки о выпусках 2.x–3.1.11 сохранены в [docs/history/](docs/history/).
