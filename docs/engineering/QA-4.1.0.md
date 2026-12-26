# QA-отчёт Pupue 4.1.0 (2026-12-25/26)

Состояние: рабочее дерево `feature/unibot-aim-assist` поверх `c0c6f2f`, без коммита.
Версия пакета: **4.1.0**. Это локальная проверка; проверки относятся к локальной сборке 4.1.0 до публичного выпуска 5.0.0.

## Что реально прогнано

| Проверка | Результат |
| --- | --- |
| `cargo fmt --all -- --check` | OK |
| `cargo clippy --all-targets -- -D warnings` | OK, 0 предупреждений |
| `cargo test --all-targets` | **295 passed** (276 lib + 10 CLI + 9 release manifest), 1 ignored (живой UI-тест Control Center), 0 failed |
| `cargo test --lib live_control_center_roundtrip -- --ignored --nocapture` | OK: окно 1024×672 внутри экрана 1568×1080; save/ESC/WM_CLOSE/ошибка сохранения — все 4 фазы |
| Live-reload smoke (headless `--seconds 5`, внешняя правка `config.json`) | после `aim_enabled=true` без перезапуска: 151 кадр, 106 aim-кадров, `aim.enabled=true` |
| Симулированный 5-секундный modal-блок с живой v8-платой (временный debug-hook, затем удалён; trigger armed, 14-секундный прогон) | сессия `Активен`, 14.0 с, 0 реконнектов, `trigger_on=true`, fps ~73, max_gap 20.97 мс; `host_timeouts` на плате был 1 до и остался 1; после выхода `--board-status` показал `trigger_on=false`. Промежуточный прогон до завершения правки давал `board status timeout` + 1 реконнект. |
| `--aim-bench --seconds 1 --json` (релиз 4.1.0, 256×256, 60 fps limit) | 57 кадров (56.98/s), frame_ms p50 6.34 / p95 9.57 / p99 10.10; errors=0 |
| `--aim-preview build/aim-preview.bmp` | OK: BMP 520×256 (оригинал 256 + gap 8 + маска 256), 399 414 байт, читается .NET; боксов 0 на текущем экране |
| `--selftest --deep` релизного `dist/pupue.exe` на чистом `PUPUE_DATA_DIR` | OK: DPAPI, release manifest Ed25519+SHA-256, firmware bundle, Flash available |
| `--check-update dist` | `{"installed":"4.1.0","status":"current","verified_version":"4.1.0"}` |
| `--version` | `Pupue 4.1.0` |
| Сборка 4.1.0: exe → signed manifest → MSI → rehash → ZIP → finalize | OK; exe SHA-256 `cee7e742…f511`, MSI `522f7e14…89ad`, ZIP `9ab1ee0b…c8be` |
| Authenticode | `NotSigned` — сертификат не настроен; signed-путь workflow не проверялся вживую |

## Что НЕ проверялось на железе

- Аппаратный aim: движение через `CMD_AIM_MOVE`, отдача в обоих режимах, F2-выключение, hold-key, v8-вето для recoil-only на v7, STOP при паузе.
- Настоящий `Control Center` на живой сессии с платой (save → refresh → arm), F2/tray-переключатели на живой сессии; проверены live UI-автотест и симуляция блокировки цикла.
- **Проверено 26.12.2026:** реальный флеш firmware 8 — `flash.log`: `result ok port=COM11`, `verify_restart ok`; read-only `--board-status`: firmware 8, build 26969, `eeprom_ok=true`, `CAP_AIM_MOVE`, `caps=511`, `host_timeouts=1` уже в счётчике платы.
- 24-часовой soak, смена разрешения/DPI на живом дисплее, resume из сна с открытым aim.
- Authenticode с публично доверенным сертификатом; реальный GitHub Actions run с секретами.
- Юридическая совместимость GPL-3.0-or-later host-кода и USB Host Shield 2.0 (GPL-2.0, `Open legal review`).

## Ручная аппаратная приёмка (для v8)

1. Прошить `firmware/` (firmware 8) через `--flash` или трей; дождаться `verify_restart ok`; `--board-status` должен показать `firmware=8`, `CAP_AIM_MOVE`.
2. Запустить Control Center (N), убедиться, что статус платы и aim-capability зелёные; сохранить `aim_enabled=true`, `aim_hold_keys=rmb`; проверить, что настройки применились без перезапуска.
3. Удерживая RMB, убедиться, что наведение идёт через HID и не двигает курсор при отпущенной кнопке; F2 выключает и наведение, и отдачу; A/J в трее переключают независимо.
4. Включить `aim_recoil_enabled`; проверить `move` и `offset`, `aim_recoil_recover`, отсутствие ухода offset в минус.
5. Нажать паузу (P) и спровоцировать потерю ответа/отключение USB: убедиться, что STOP не оставляет плату вооружённой, reconnect идёт без auto-arm, а `startup_failed` сам переподключается после подключения платы.
6. Проверить `--aim-bench --seconds 5` на игровом разрешении (FOV 256/512/1024) и `--aim-preview`: FOV-рамка совпадает с целью, маска соответствует выбранному HSV, прямоугольники покрывают цель.
7. Сменить разрешение/DPI и выйти из сна: aim-захват должен переоткрыться без перезапуска; в отчёте `frame_health`/`aim` не должны быть нулевыми после ошибок.
8. Просмотреть `--doctor --json`, отчёт `R`, `--support-bundle`: нет ключей/путей, блок aim присутствует.

## Ограничения текущего приёмочного статуса

До прохождения шагов 1–8 ветку нельзя называть аппаратно проверенной. Host-тесты, UI-автоматизация и release smoke подтверждают только программную часть.
