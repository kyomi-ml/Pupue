# Архитектура Pupue 5.0.0

## Silune

Окно `src/silune/native.rs` создаёт изолированный WebView2 и встраивает локальный интерфейс из `frontend/silune.html`. Ресурсы передаются при инициализации. Сборка исходников интерфейса и его лицензий описана в [руководстве разработчика](https://github.com/kyomi-ml/Silune/blob/master/frontend/README.md).

- В рабочем режиме владелец платы — цикл `src/runner.rs`. Он отвечает на команды, помечает снимки номером подключения и ревизией. При смене подключения команды активации из старого сеанса отклоняются. Очередь паузы обслуживается раньше обычных команд.
- Профиль читает и записывает отдельный обработчик. При применении редактор сверяет исходную, текущую и предложенную версии. Состояние диска и ответ платы показываются отдельно. Фоновая запись отчёта не запускает вторую задачу до завершения первой.
- При запуске `--silune` рабочий сеанс отсутствует. Явная проверка устройства читает один ответ в отдельном обработчике и закрывает соединение. Процесс защищён общей блокировкой экземпляра.
- Положение обычного окна и визуальные предпочтения хранятся отдельно от конфигурации платы. Встроенный обработчик принимает только известные действия, а интерфейс сохраняет черновики между разделами.

См. [текущую проверку](QA-5.0.0.md). Упоминания 4.1.0 ниже относятся к предыдущей ветке.

## Поток данных

```text
CLI (cli.rs + main.rs) / Control Center / tray menu
  ├─ offline: selftest / diagnostics / reports / profiles / recovery / doctor / aim-bench / aim-preview
  └─ runtime (runner.rs) — единственный владелец HID, захвата и сессии
       ├─ Config (config.rs) ── seal v5 (integrity.rs) ── DPAPI (profile_secrets.rs)
       ├─ ConfigWatch — live reload безопасного подмножества config.json
       ├─ ScreenCapture GDI (screen.rs) → Frame BGRA → Detector (detect.rs)
       ├─ policy: SessionState / GatePolicy / ColorTracker (simple.rs)
       ├─ AimRuntime (aim_runtime.rs) → aim (aim.rs) → private FOV ScreenCapture
       │     → CMD_AIM_MOVE → hidlink.rs → win_hid.rs → Win32 HID
       ├─ RawHidLink (hidlink.rs) → protocol v5 Codec (codec.rs)
       ├─ hotkeys.rs + CaptureEnvironment + wintimer.rs + priority.rs
       ├─ logger.rs + journal.rs + diagnostics.rs + StallWatchdog
       └─ tray.rs / terminal_panel.rs (Win32 tray / headless) + control_center.rs (opt-in window)
```

`runner::Runner` — один поток-владелец HID, nonce/seq, armed/gate/UI, capture и aim. `StallWatchdog` (2 с) только читает heartbeat и при зависании шлёт `CMD_TRIGGER_STOP`; время открытого меню/Control Center/короткого update-check не считается зависанием. `CaptureEnvironment` сообщает о сне/смене раскладки; `wintimer` даёт 1 мс разрешение; `priority` повышает класс только на armed.

## Модули

| Слой | Файлы | Назначение |
| --- | --- | --- |
| Протокол | `codec.rs` | v5: frame/MAC/nonce, PING/PONG, команды, parsers; `CMD_AIM_MOVE` (0x0F), `CAP_AIM_MOVE` |
| Конфиг | `config.rs`, `integrity.rs`, `profile_secrets.rs`, `profiles.rs`, `profile_history.rs`, `profiles_transfer.rs`, `paths.rs` | defaults/validate/save, **seal v5** (`seal_ok`), DPAPI, presets, история, миграция, live-safe reload; HSV/hotkey validation |
| Aim | `aim.rs`, `aim_runtime.rs`, `aim_bench.rs` | HSV/dilation/компоненты/FOV-first выбор, контроллер/remainder/recoil; FOV-захват, отправка `CMD_AIM_MOVE`, F2/recoil gating, preview/bench |
| Детектор/захват | `detect.rs`, `screen.rs` | строгая RGB-семантика; GDI BitBlt, мониторы, DPI v2, CaptureEnvironment, clamp окна |
| HID | `win_hid.rs`, `hidlink.rs` | SetupAPI/HID enumeration, overlapped I/O, handshake, stats, gate, STOP, selftest, diag, reconnect, stats quality counters |
| Ввод/таймеры | `hotkeys.rs`, `console_input.rs`, `wintimer.rs`, `priority.rs` | GetAsyncKeyState, shutdown, 1 мс таймер, HIGH_PRIORITY_CLASS только на armed |
| Политика/runtime | `simple.rs`, `runner.rs` | pure-переходы armed/pause/gate/TTL; I/O-цикл, pause fail-closed, startup retry, live reload, policy push, отчёты |
| Интерфейс | `tray.rs`, `terminal_panel.rs`, `control_center.rs` | трей/меню/галочки/уведомления; headless; опциональное Win32-окно настроек |
| Диагностика | `diagnostics.rs`, `power_diagnostics.rs`, `journal.rs`, `doctor.rs`, `health.rs`, `performance.rs`, `trend.rs`, `capture.rs`, `pacing.rs`, `logger.rs` | отчёты/сравнение/тренды, реальные `frame_health`/quality, aim-блок, CSV power, журнал, измерения |
| Бенчмарки | `mouse_bench.rs`, `mouse_check.rs`, `hardware_lab.rs` | Raw Input direct, board counters, пассивные проверки кнопок/колеса, Hardware Lab |
| Прошивка/возврат | `winusb.rs`, `image_info.rs`, `firmware_update.rs`, `release.rs`, `restore_point.rs`, `recovery.rs` | USB identity/INF, manifest/HEX/backups, AVRDUDE/Caterina wizard, **release schema 2**, restore points, repair |

## Инварианты рантайма

1. **Один владелец.** HID/nonce/seq/armed/gate/tracker меняет только `Runner`; фоновые потоки HID не трогают. `RawHidLink` дополнительно сериализует handle своим mutex.
2. **STOP и disarm.** Пауза/смена раскладки/выход/закрытие требуют подтверждённого STOP. Если pause STOP не подтверждён после 3 попыток, link принудительно закрывается (без ещё одного confirm), connected=false, reconnect unarmed. После reconnect auto-arm разрешён только для потери связи; ожидание отпускания gate. `startup_failed` повторяет `open_board(true)` раз в 2 с (лог rate-limited 10 с); `R` — отчёт, `C` — reconnect. Watchdog шлёт `CMD_TRIGGER_STOP` (trigger-подсистема); штатный хост в паузе не тикает aim. Пока owner блокирован в модальном UI (трей-меню, Control Center, update-check, support bundle), watchdog раз в ~1 с шлёт аутентифицированный `CMD_NOISE` (board `lastHostMs` не истекает), а после возврата freshness STATS сбрасывается по локальному gap (`last_loop_seen`); обычные быстрые итерации gap не двигают, поэтому реальный board-status timeout остаётся 3.5 с.
3. **Цветовой триггер.** `report_decision` не даёт `True` без armed/trigger_on/гейта; PC-гейт перепроверяется после `grab()`; TTL refresh ≤ TTL/2 с 20 мс floor; false отправляется при смене/паузе. `GatePolicy` и `build_gate` полностью описывают board-side policy; `refresh_after_settings`/live reload пушат новую политику только по подтверждённому link.
4. **Aim gating.** Нужны `aim_enabled || aim_recoil_enabled` → firmware 8 + `CAP_AIM_MOVE` (v7 отклоняется на старте/reconnect); `F2` и `set_enabled(false)` сбрасывают controller/recoil/remainder и глушат оба; `aim_active = aim_enabled && aim_state && hold`, `recoil_active = recoil_enabled && aim_state`. `AimRuntime::tick` с `link=None` — dry-run; отправка только через `RawHidLink::aim_move` и только при связи/capability. `aim_move`/firmware режут шаг ±512; saturated считается. Display/resume переоткрывает приватный aim-захват (`on_display_change`) и сбрасывает motion.
5. **Seal-модель.** `Config.seal_ok` фиксируется при load (unsealed=true; valid=true; invalid=false). `Config::save()` не пишет при invalid seal; при valid/unsealed сохраняет и пересчитывает v5, если seal есть. `--seal-config` — единственный явный repair; `--enable-aim`/`--disable-aim` отказывают при invalid seal. v5 покрывает все `DEFAULTS`; v2/v3/v4/legacy digest проверяются для совместимости.
6. **Single-writer и live reload.** `Global\pupue-trigger` держит runtime; мутирующие CLI-команды и `--control-center` проверяют его и возвращают 3. `ConfigWatch` (mtime+size) в главном цикле подхватывает внешние правки; применяет только source_ok + валидная печать, не меняя `dry_run`/`hid_*`/`auth_key`/`expected_build`/`board_trigger`; иначе WARN. Control Center пишет профиль через `Config::save` (клон) и возвращает Saved → `*cfg=edited`, `refresh_after_settings`.
7. **Наблюдаемость.** `capture_report_json` — один источник `frame_health` для `PUPUE_CAPTURE`, `report_snapshot` и health-теста; quality берётся из счётчиков link; блок `aim` — из `AimRuntime`; отчёт/журнал не рисуют нули.

## Форматы и совместимость

- **Protocol v5 / firmware v8.** Golden-векторы в `codec::tests` (mix32, key fingerprint, tag24, mac40, seq0/seq7) совпадают байт-в-байт. `CMD_AIM_MOVE` аддитивен; v7-платы работают только при выключенных aim/recoil. `CAP_AIM_MOVE=1<<7`; `CMD_FLOOD_PER_SEC=400`, counter uint16.
- **Seal v5.** HMAC-SHA256 по canonical JSON всех 86 ключей `config::DEFAULTS` (без `config_seal`), ключ — строка `auth_key`. v4 golden `v4:cd36…2a65` сохранён; v2/v3/v4/дайджест проверяются. `recovery::is_protected_valid` принимает v5.
- **Конфиг.** schema 1, unknown/retired keys сохраняются; диапазоны/предупреждения; aim HSV нормализуется; `aim_lower_color` > `aim_upper_color` предупреждает (детектор non-wrapping). `aim_hold_keys`/`aim_toggle_key` проверяются через `hotkeys::combo_codes`.
- **Отчёты/CSV/бэкапы.** JSON-схемы сохранены; `report_snapshot` теперь содержит полный `frame_health`, `quality` (реальные counts) и `aim`; `PUPUE_CAPTURE` также `aim`. Бэкап прошивки/Python-канонический JSON сохранены. `--check-update` понимает manifest schema 1 и 2; финальный schema 2 покрывает 7 файлов.
- **Пути.** Debug — репозиторный `config.json`; release — `%LOCALAPPDATA%\Pupue\config.json` (создаётся из вшитого default). Относительный `log_file` всегда AppData; абсолютный уважается. Firmware bundle распаковывается в `%LOCALAPPDATA%\Pupue\firmware_update`. `--config`/env override сохраняются.

## Проверка и ограничения

- `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` — зелёные (295 passed, 1 ignored live UI). `QA-4.1.0.md` содержит фактические прогоны: live UI Control Center (4 фазы), live reload (151 кадр/106 aim), aim bench, release selftest/check-update, BMP preview.
- Аппаратная часть 4.1.0: флеш v8 и read-only probe подтверждены 26.12.2026 (`flash.log` result ok COM11; firmware 8/build 26969, `CAP_AIM_MOVE`, `caps=511`). Не проверены реальный `CMD_AIM_MOVE`, recoil/F2/STOP-veto на живой плате, смена дисплея и soak — по 8-шаговой матрице QA.
- Aim сейчас использует отдельный FOV-захват и аллокации mask/dilation на кадр; единый capture-конвейер и zero-alloc scratch — следующая оптимизация. Трекинг/гистерезис целей и multi-range HSV не реализованы.
- Control Center не полноценный редактор всех полей и не форсирует тёмную тему; это компактное окно 36 trigger/aim полей. SBOM минимальный; `build_inputs` верификатором не перечитываются. USB Host Shield GPL-2.0 compatibility — открытый legal review.
- Старые материалы исследования (`analysis-*.md`, `docs/history/`) — архив Python-базы 3.1.11; актуальная картина здесь, в `README.md`, `STATUS.md`, `AIMBOT.md`, `RELEASE-SECURITY.md`, `QA-4.1.0.md`.
