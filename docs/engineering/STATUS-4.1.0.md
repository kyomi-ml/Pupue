# Состояние проекта Pupue 4.1.0

Актуально на 2026-12-25/26. Ветка `feature/unibot-aim-assist`; база — `c0c6f2f`. Изменения не закоммичены. Это замена устаревшего «актуального» блока 4.0.0; историю версий и старые прогоны см. в `CHANGELOG.md`, `docs/history/` и git.

## Коротко

- **Версия:** 4.1.0 (Cargo.toml/lock, app.rc, README, manifest; MSI/ZIP-имена 4.1.0).
- **Тесты:** 295 passed + 1 ignored (276 lib, 10 CLI, 9 release-manifest). `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo check --all-targets` — OK.
- **Release-сборка 4.1.0:** локальный `dist/` пересобран: exe `cee7e742…f511`, MSI `522f7e14…89ad`, ZIP `9ab1ee0b…c8be`; финальный Ed25519 manifest schema 2 на 7 файлов; `--selftest --deep` и `--check-update dist` — OK; Authenticode `NotSigned` (сертификата нет). На GitHub 4.1.0 не публиковался.
- **Реализовано:** seal v5 (все 86 DEFAULTS, запрет self-heal, `--seal-config` repair), single-writer guard (exit 3), Control Center (Win32, 36 полей, live-тест), onboarding v2, трей Aim/Recoil/Preview/Reconnect + галочки состояния, live reload config, pause fail-closed/startup retry, реальные health/quality/aim-метрики, FOV-first выбор, clamp ±512/negative recoil, display reopen, `--aim-bench`/`--aim-preview`, release schema 2 + MSI rehash + GPL notices + CI all-branches + docs. После жалобы на таймауты: long modal UI больше не считается ошибкой платы — STATS freshness grace по локальному gap + watchdog keepalive `CMD_NOISE`; проверено на живой v8-плате.
- **Не сделано/не проверено:** аппаратный aim/recoil/F2/STOP-veto и soak; настоящий Control Center на живой сессии с платой (live-тест UI и симуляция блокировки есть); реальные клики мышью в Control Center; Authenticode с настоящим сертификатом; true single-capture pipeline/zero-alloc aim scratch; tracking/hysteresis/multi-range HSV; полный GUI/графики; юридический разбор USB Host Shield GPL-2.0-only. **Флеш v8 и read-only probe подтверждены 26.12.2026** (`flash.log`: result ok COM11; firmware 8/build 26969, `CAP_AIM_MOVE`, `caps=511`). См. `QA-4.1.0.md`.

## Что проверено собственными запусками

| Проверка | Результат |
| --- | --- |
| `cargo test --all-targets` | 276 lib passed / 1 ignored, 10 CLI, 9 release; exit 0 |
| `cargo clippy --all-targets -- -D warnings` | exit 0 |
| `control_center::live_tests::live_control_center_roundtrip --ignored` | exit 0; 1024×672 client внутри 1568×1080; save/Esc/WM_CLOSE/save-refusal |
| live-reload smoke (внешняя правка config.json при `--seconds 5`) | 151 кадр, 106 aim-кадров, aim.enabled=true после правки |
| Симуляция 5-секундного modal-блока на живой v8-плате (debug-hook, затем удалён; 14 с) | сессия `Активен`, 0 реконнектов, `trigger_on=true`, fps ~73, max_gap 20.97 мс; `host_timeouts` до/после = 1/1; после выхода trigger_on=false. До завершения правки: `board status timeout` + 1 реконнект. |
| `--aim-bench --seconds 1 --json` (4.1.0 release) | 57 frames, 56.98/s, p50 6.34 / p95 9.57 / p99 10.10 ms, errors=0 |
| `--aim-preview` | BMP 520×256, 399 414 B; читается; боксов 0 на текущем экране |
| `dist/pupue.exe --selftest --deep` (чистый PUPUE_DATA_DIR) | OK: DPAPI, Ed25519 manifest, firmware bundle, flash available |
| `dist/pupue.exe --check-update dist` | installed 4.1.0, current, verified 4.1.0 |
| `--version` | Pupue 4.1.0 |

Подробные команды, хэши, ограничения и 8-шаговая аппаратная матрица — в [QA-4.1.0.md](QA-4.1.0.md).

## Что реализовано в 4.1.0

### Целостность, конфиг, single-writer

- `integrity.rs`: v5-печать по всем `config::DEFAULTS` (86 ключей) через canonical py_json/HMAC-SHA256; v2/v3/v4 + legacy digest проверяются; golden v4 сохранён; `seal()` создаёт v5; `recovery` принимает v5.
- `config.rs`: `seal_ok` в Config; `save()` отказывает при invalid seal без записи/бэкапа, при valid/unsealed сохраняет; v4 апгрейдится до v5; unsealed остаётся unsealed; F-01 DPAPI fallback сохраняется. Добавлены нормализация/предупреждения aim HSV и aim hotkeys.
- `main.rs`: `--enable-aim/--disable-aim` требуют source_ok + seal_ok, не «лечат» invalid seal; `--seal-config` — явный repair; `--protect-profile`, `--restore-profile`, `--enable/disable-aim`, `--seal-config` проверяют `Global\pupue-trigger` (OpenMutexW), при запущенном экземпляре exit 3. `--control-center` требует читаемый профиль и берёт single-instance lock.
- `runner.rs`: `ConfigWatch` live reload; валидные правки применяются, invalid/печать/источник отклоняются, `dry_run`/`hid_*`/`auth_key`/`expected_build`/`board_trigger` требуют restart; Control Center save → refresh → push policy; `toggle_aim/recoil`; `aim_metrics` в capture/report.
- `paths.rs`: относительные логи всегда `%LOCALAPPDATA%\Pupue`; абсолютный `log_file` уважается.

### Aim и runtime

- `aim.rs`: `AIM_MOVE_MAX=512`; FOV-центр от фактического кадра; **FOV-first** target selection (намеренное отличие от Unibot); `last_saturated`, `clear_remainder`; clamp recoil offset `0..=max_offset`; тесты обновлены.
- `aim_runtime.rs`: F2/pause gating aim+recoil; recoil-only стартует armed; `on_display_change`; `is_enabled/set_enabled/is_motion_armed/motion_has_target/last_error_text`; `saturated_ticks`; remainder cleanup; `save_preview` BMP; тесты.
- `hidlink.rs`: host-side clamp ±512; stats_reply/late/miss counters; `aim_move`.
- `runner.rs`: v8/CAP-гейт для aim **или** recoil; pause fail-closed (3 confirm → force_close_link → paused reconnect); startup retry/rate-limited log; R=report/C=reconnect; aim capture reopen на Display/Resume; реальные frame_health/quality; `aim` в отчётах; Reconnect.
- `tray.rs`/`terminal_panel.rs`: галочки Pause/Trigger/Aim/Recoil, пункты Aim/Recoil/Preview/Reconnect/Control Center, статус aim/F2, onboarding-v2, help.

### Новые интерфейсы

- **Control Center** (`src/control_center.rs`, ~2.7k строк): Win32 top-level окно, 2 колонки, 36 полей (13 trigger + 23 aim), 4 ComboBox, 3 checkbox, статус платы/прошивки/protocol/aim_capable; validation warnings + OK/Cancel; save через клон Config (оригинал не мутирует до успеха); ошибка save оставляет окно и введённые значения; Esc/WM_CLOSE = отмена. Тёмная тема не форсируется. 8 unit + 1 ignored live-тест.
- `--aim-bench` (3 с по умолчанию, `--json`), `--aim-preview BMP`, `--control-center`. Трей `B` сохраняет `reports\aim-preview.bmp` и открывает его.
- `--aim-bench` не требует платы и не шлёт HID; `--aim-preview` не шлёт HID.

### Release / лицензии / CI

- `scripts/release_manifest.mjs`, `package_release.mjs` (payload), `finalize_release.mjs` (финальный manifest), `write_sha256.ps1`; `build_msi.ps1` больше не дублирует sidecar-логику; `.msi.sha256` пересчитывается после Authenticode.
- `src/release.rs`: schema 1+2; exe+sidecar обязательны; все присутствующие перечисленные файлы проверяются; имена контейнеров привязаны к версии; непокрытые/неизвестные файлы отклоняются; тесты `tests/release_manifest.rs` (9).
- `release.yml`: build→sign exe→prepare→MSI→sign MSI→rehash→ZIP→finalize→verify→attest→publish; добавлены fmt/clippy, проверка 7-file manifest, ZIP/portable install smoke, GPL files, attestation manifest/SBOM/sidecars. `ci.yml`: push на все ветки.
- `install.ps1`: обязательные sidecar+manifest, сверка хэшей exe/sidecar с manifest, проверка формы Ed25519, `--check-update` после хэшей, Authenticode (Valid OK / NotSigned warning / invalid fail); копирует LICENSE-MIT-PUPUE.txt, LICENSE-UNIBOT-GPL-3.0.txt, NOTICE-UNIBOT.md. `CONTRIBUTING.md` — GPL-3.0-or-later. USB Host Shield 2.0 — `Open legal review` (не решено).
- Версия 4.1.0; `--version`/manifest/MSI/ZIP/README согласованы; release scripts читают версию из Cargo.toml.

### Документация

- Обновлены: README.md, README.en.md, CHANGELOG.md, SUPPORT.md, PERFORMANCE.md, PRIVACY.md, SECURITY.md, AIMBOT.md, ARCHITECTURE.md, RELEASE-SECURITY.md, MSI README; новый QA-4.1.0.md. В `IMPROVEMENTS.md` — секция статуса 4.1.0; старый независимый аудит оставлен как история.

## Ограничения и следующие шаги

1. **Hardware gate:** флеш v8 и read-only `--board-status` уже подтверждены 26.12.2026. Осталось проверить aim/recoil/F2/pause/STOP/reconnect/display/soak по QA-матрице. Без этого нельзя называть ветку аппаратно проверенной.
2. **Capture/perf:** объединить trigger+aim захват, переиспользовать scratch-буферы детекции, измерить 512/1024 FOV; сейчас два GDI-захвата и аллокации на кадр.
3. **Aim 2.1:** гистерезис/удержание цели, multi-range HSV (wrap red), HUD/игровые зоны, калибровка counts/px и чувствительности; UI-редактор всех aim-полей.
4. **Trust/release:** Authenticode с реальным сертификатом, signed workflow run; это не проверялось. SBOM расширить (licenses/purl/граф), verifier `build_inputs`; USB Host Shield GPL-2.0-only → юридическое решение (возможно, замена/иное лицензирование firmware).
5. **Setup:** onboarding-v2 + Control Center со статусом/валидацией — текущий setup-поток; отдельный многошаговый мастер и Aim Calibration Lab с живым оверлеем остаются идеями, не 4.1.0.
6. **Legacy/cleanup:** старые TUI-поля `ui_*` и неиспользуемые `watchdog_enabled`/`watchdog_timeout_ms`/`disarm_on_focus_loss`/`max_frame_age_ms` всё ещё валидируются/сохраняются, но не управляют runtime (watchdog жёстко 2 с). Аудит зафиксировал это; в 4.1.0 не менялось.

## Ограничения, признанные в 4.0.0 (исторические)

- Реальный флеш/живой probe 23.12.2026: firmware 7, build 26969, COM11. **Обновление 26.12.2026:** firmware 8 прошит успешно, read-only probe подтвердил v8/build 26969; реальный aim/recoil и soak всё ещё не проверены.
- Аппаратные бенчмарки, Hardware Lab, mouse-bench/check/test, register-board, soak, restore point на реальной подписи не прогонялись.
- Python-тулинг остался в `legacy/python-3.1.11.zip`; сборка/тесты Rust — актуальные. `docs/history/` — архив 3.1.11.
