# Pupue 4.0.0 — нативный Rust-порт

Pupue — консольная панель для Windows, которая наблюдает небольшой участок экрана (по умолчанию 5×10 px), распознаёт заданный цвет и передаёт состояние «цвет есть / цвета нет» плате Leonardo по защищённому RawHID-каналу. Кнопка-гейт, задержка, удержание, лимит частоты и TTL цвета принадлежат прошивке; при потере связи с платой захват продолжается локально.

Этот репозиторий — полный перенос **хостовой части** Pupue 3.1.11 с Python на Rust. Прошивка `firmware/` осталась на C++: это ATmega32U4 + Arduino AVR core + USB Host Shield 2.0, и её контракт (protocol v5, firmware v7, раскладка EEPROM/команд) сохранён байт-в-байт. Python-версия заморожена в [legacy/python-3.1.11.zip](legacy/python-3.1.11.zip) и не участвует в сборке, тестах или работе приложения; исходная точка — git-тег `python-3.1.11-baseline`.

## Состояние

- Ядро перенесено и покрыто тестами: протокол, конфиг и печати v2/v3/v4, DPAPI, профили и история, детектор, GDI-захват, Win32 HID, диагностика, отчёты, бенчмарки мыши, Hardware Lab, питание, прошивочные форматы, восстановление и restore point.
- `cargo test --all-targets` — **211 тестов** (206 модульных + 5 CLI-интеграционных), все проходят; сборка без предупреждений.
- Готовый релизный бинарник: [dist/pupue.exe](dist/pupue.exe) (x64, Windows). Собран из текущего исходника `cargo build --release`.
- Подробно о переносе и осознанных отличиях: [docs/rust-port/PORT-STATUS.md](docs/rust-port/PORT-STATUS.md), [docs/rust-port/ARCHITECTURE.md](docs/rust-port/ARCHITECTURE.md).
- Независимый аудит и приоритизированные улучшения: [docs/rust-port/IMPROVEMENTS.md](docs/rust-port/IMPROVEMENTS.md).
- Исходные материалы исследования: [docs/rust-port/analysis-core.md](docs/rust-port/analysis-core.md), [analysis-runtime-ui.md](docs/rust-port/analysis-runtime-ui.md), [analysis-ops.md](docs/rust-port/analysis-ops.md).

## Быстрый старт

Нужны Windows 10/11 x64, Rust 1.85+ (проверено на 1.97.1) и MSVC Build Tools. Обычная сборка:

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
.\dist\pupue.exe
.\dist\pupue.exe --dry-run --seconds 5
.\dist\pupue.exe --config C:\path\to\config.json
```

`dist\config.json` — рабочий профиль рядом с бинарником; для `cargo run`/debug-сборки берётся `config.json` из корня репозитория. Если соседнего профиля нет, release-сборка ищет `%LOCALAPPDATA%\Pupue\config.json`, затем шаблон рядом с exe. Каталоги можно переопределить переменными `PUPUE_APP_DIR`, `PUPUE_DATA_DIR`, `PUPUE_BUNDLE_DIR`, `PUPUE_FIRMWARE_BUNDLE`.

## Что умеет Rust-приложение

- Захват области через GDI BitBlt (физические пиксели, per-monitor DPI aware v2 сначала, старые API только как fallback), выбор монитора, смещение и размер зоны, переоткрытие после сна/смены раскладки.
- Детектор с точной семантикой оригинала: строгие неравенства по каналам, `tol=max(1,tolerance)`, достаточно одного пикселя; отношение показывается только как информация.
- RawHID protocol v5: `PING/PONG`, 40-битный MAC, nonce, последовательности, POLICY/TRIGGER/STOP, статистика, selftest, диагностические сэмплы, шум, повторное подключение.
- Безопасная политика: положительное состояние не отправляется без armed/trigger_on/гейта; PC-клавиатурный гейт перепроверяется после захвата перед отправкой; при смене раскладки/паузе подтверждается STOP; после обрыва авто-возврат разрешён только для двух причин; при переподключении без auto-resume плата остаётся разоружённой.
- Компактная интерактивная панель в терминале (crossterm): мониторинг, диагностика, справка, настройки, логи, сохранение отчёта. Ctrl+C/Q — выход с подтверждённым STOP. Неинтерактивный/stdout-перенаправленный запуск не рисует панель.
- Диагностика и отчёты TXT+JSON, сравнение отчётов, тренды, power compare, Hardware Lab, mouse bench (direct/board), mouse check/test, direct button test, профили/история, recovery, restore points.
- DPAPI-защита `auth_key` и сохранение режима защиты при аварийном fallback на `.bak`; `--protect-profile`, `--seal-config`.

### Клавиши интерактивной панели

| Клавиша | Действие |
|---|---|
| `P` | пауза / продолжить; захват и команды на плату останавливаются |
| `T` | включить/выключить цветовой триггер |
| `D` | диагностика; `←→↑↓` сдвигают зону на 1 px; `D`/`Esc` — назад |
| `S` | настройки: `↑↓` поле, `←→` изменение, `Enter` сохранить, `Esc` отменить |
| `G` | циклически сменить кнопку-гейт (сохраняется в профиль) |
| `R` | сохранить отчёт TXT+JSON в `%LOCALAPPDATA%\Pupue\reports` |
| `F` | мастер прошивки (если разрешён профилем) |
| `H` | справка |
| `Q` / `Ctrl+C` | выход: STOP плате, закрытие HID и захвата |

Русская раскладка для P/T/D/H/S/G/R/F/Q поддерживается. В панели настроек меняются FPS захвата, темп серии, разброс, лимит нажатий, вероятность пропуска, допуск цвета, ширина/высота зоны, гейт, always_enabled, шум, тема, плотность, свечение и анимация. Часть настроек применяется сразу; смена гейта/политики переотправляется на плату.

## CLI

```text
pupue.exe --selftest | --dry-run --seconds N | --config PATH | --stock
pupue.exe --doctor | --history | --replay [SESSION] | --recovery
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

`--version`, `--help` и взаимоисключающие флаги соответствуют исходному argparse-интерфейсу. `--report-trends` без аргументов берёт последние 20 отчётов. `--check-update` без аргумента проверяет `updates/` рядом с приложением.

## Совместимость профилей и протокола

- `config.json` schema 1 читается с теми же значениями по умолчанию, диапазонами, предупреждениями и сохранением неизвестных/устаревших ключей.
- Печати v2/v3/v4 и старый неподписанный дайджест проверяются с точным Python-совместимым JSON (`sort_keys=True`, `ensure_ascii=True`, пробелы по умолчанию). Golden-векторы из 3.1.11 проходят; печать корневого `config.json` проверяется в `--selftest`.
- `auth_key_protected` (DPAPI, user scope, UI forbidden) читается и сохраняется; конфликт `auth_key` + `auth_key_protected` отклоняется. При повреждённом primary и защищённом `.bak` режим DPAPI не теряется при следующем `save`.
- История профиля (до 20 ревизий), presets, portable transfer и restore points сохраняют прежние имена/лимиты; операции записи идут через именованный mutex профиля и атомарную замену с `.bak`.
- Команды/раскладка protocol v5 и firmware v7 не менялись. `--stock` подставляет 0x2341:0x8036 и stock-key 0x5EED1234.

## Архитектура в двух словах

`src/` — одна библиотека `pupue` и тонкий `main.rs`. Чистые модули (codec, config, integrity, detect, diagnostics, trend, profiles, power_diagnostics, firmware-форматы, release) не зависят от состояния UI; Windows-адаптеры (screen, win_hid, hidlink, hotkeys, priority, wintimer, console_input) инкапсулируют Win32; `runner.rs` — единственный владелец HID/захвата/сессии и компактного TUI. Подробнее — [docs/rust-port/ARCHITECTURE.md](docs/rust-port/ARCHITECTURE.md).

## Что изменилось относительно Python и что осталось

Коротко: перенесены все основные пользовательские возможности, но **не 1:1 по пикселям и анимациям**. Оригинальная 843-строчная панель с shimmer/переходами, полным dashboard/editor, экранами ресурсов/графиков и mouse-observer заменена компактной панелью и CLI-командами; портируемые data-слои для profiles/transfer/resources/health есть, но не все подключены к TUI. Создание нового restore point требует проверенного release-манифеста; в исходном дереве без firmware-бандла `--flash` недоступен, а `--usb-info`/`--licenses` работают в информационном режиме без проверки комплекта.

Rust-порт уже закрыл часть находок аудита: F-01 (режим DPAPI при fallback), F-02 (проверка клавиатурного гейта после захвата), F-06 (порядок DPI awareness), A-02 (лог не падает в `_MEIPASS`), F-07 (герметичные тесты; source-fallback для `--usb-info`/`--licenses`). Остальные пункты и приоритетный план — в [IMPROVEMENTS.md](docs/rust-port/IMPROVEMENTS.md).

## Тесты и проверки

```powershell
cargo test --all-targets                 # 211 тестов: модульные + CLI
cargo fmt --check
cargo clippy --all-targets                # 36 style warnings, ошибок нет
.\dist\pupue.exe --selftest
.\dist\pupue.exe --dry-run --seconds 1  # PUPUE_CAPTURE JSON
```

Проверено в этой среде: 206 модульных + 5 интеграционных тестов проходят; `--selftest` — OK на корневом профиле и на временном sealed-профиле; `--dry-run --seconds 1` даёт `PUPUE_CAPTURE` с `ok:true` (121 кадр, GDI); обычный 2-секундный запуск на подключённой плате завершился кодом 0 с подтверждённым STOP; source-fallback `--usb-info`, `--licenses`, `--check-update`, `--doctor`, `--profile-history`, `--recovery`, `--list-points`, `--history` проверены вручную. Аппаратные бенчмарки, прошивка и restore point на реальной подписи документально не перепроверялись — см. PORT-STATUS.

## Лицензии и исторические заметки

Уведомления AVRDUDE/сторонних компонентов: `dist\pupue.exe --licenses` (в source-сборке берётся `packaging/firmware_update_notices.txt`). Старые заметки о выпусках 2.x–3.1.11 сохранены в [docs/history/](docs/history/).
