# Aim в ветке `feature/unibot-aim-assist` — Pupue 4.1.0

> Ветка `feature/unibot-aim-assist` под **GPL-3.0-or-later**; основной `master` / v4.0.0 остаётся MIT и без aim. См. `NOTICE-UNIBOT.md`, `LICENSE`, `LICENSE-MIT-PUPUE.txt`.

## Что перенесено и что изменено

| Unibot | В этой ветке |
| --- | --- |
| `screen.py`: HSV `inRange`, `dilate` ×5, `findContours`, ближайший контур, `aim_height`, `aim_fov` | `src/aim.rs`: `bgra_to_mask`, `dilate_mask`, `bounding_rects`, `nearest_target`, FOV-first `select_target`, `detect_target` |
| `cheats.py`: `calculate_aim` (speed, y multiplier, smoothing `k = 1 - factor/1.25`) | `AimController::calculate_aim` / `calculate_aim_with_recoil` |
| `base_mouse.py`: дробный remainder перед `int()` | `AimController::apply_move` + remainder; шаг на ось ограничен `AIM_MOVE_MAX=512` (firmware limit), излишек целой части не переносится |
| Recoil: `move` и `offset`, `recoil_x/y`, `max_offset`, `recover` | `RecoilState::update`, `RecoilSettings`, `aim_recoil_*`; offset клампится в `0..=max_offset` |
| WinAPI / Interception / serial вызов | **Не используется.** Движение уходит только через `CMD_AIM_MOVE` в прошивку Arduino и `Mouse.move` |
| Debug-окно OpenCV | Не переносилось; вместо него `--aim-preview` BMP и `--aim-bench` |
| Triggerbot Unibot | Заменён существующим цветовым триггером Pupue — он не изменён |
| Rapid-fire Unibot | `trigger_mode`, `max_clicks_per_sec`, `hold_*`, `delay_*` существующего триггера |

Исходные файлы Unibot: `src/screen.py`, `src/cheats.py`, `src/mouse/base_mouse.py`, `src/configReader.py`; Copyright (C) 2026 vike256. Порт — Rust + оригинальные изменения прошивки Pupue.

### Намеренные отличия 4.1.0

- **FOV-first:** сначала отбрасываются контуры вне aim FOV, затем выбирается ближайший *внутри* FOV. В оригинальном Unibot ближайший контур вне FOV давал `None`, даже если другая цель была внутри FOV. Это осознанно исправлено; `nearest_target`/`Detection::closest` по-прежнему показывают общий ближайший контур для диагностики.
- **Фактический центр кадра:** `detect_target` считает центр от `width/2,height/2` уже захваченного кадра, а не от запрошенного `capture_fov_x/y`: окно на краю монитора может быть урезано `screen::zone_in_rect`.
- **Единый kill switch:** `F2` и `AimRuntime::set_enabled(false)` выключают и наведение, и отдачу и сбрасывают controller/recoil/remainder. `aim_state` стартует `true` для любого runtime (включая recoil-only).
- **Recoil-only:** `aim_enabled=false, aim_recoil_enabled=true` работает на firmware 8; для любого из этих флагов нужен `CAP_AIM_MOVE`. На v7 старт отклоняется. `Aim`/`Отдача` (`A`/`J`) — отдельные переключатели.

## Как включить

1. Запускайте **сборку 4.1.0** (`dist\pupue.exe`), а не старые артефакты в `dist\v4.0.0-release\`. Прошейте firmware 8 (`--flash` или трей → «Прошивка Leonardo…»): нужны два RESET — вход в bootloader и после подтверждения бэкапа. `--board-status` должен показать `firmware=8` и `CAP_AIM_MOVE`.
2. Откройте **Control Center** (`N` в трее или `pupue.exe --control-center` при закрытом экземпляре) и включите `aim_enabled`/`aim_recoil_enabled`. Альтернативы: трей `A`/`J`; `pupue.exe --enable-aim` / `--disable-aim` при закрытом приложении. CLI и Control Center пересчитывают печать v5.
3. Запустите/оставьте Pupue в трее. Удерживайте `aim_hold_keys` (по умолчанию `rmb`). `F2` временно выключает наведение + отдачу. Настройки применяются после сохранения Control Center или валидной правки `config.json` (live reload); изменения, меняющие `dry_run`/`hid_*`/`auth_key`/`expected_build`/`board_trigger`, требуют перезапуска.
4. Проверьте детектор без платы: `pupue.exe --aim-bench --seconds 3` (замер FOV+HSV) и `pupue.exe --aim-preview build\aim-preview.bmp` (BMP: слева кадр с красной рамкой FOV и зелёными bbox, справа HSV-маска). Из трея `B` сохраняет `%LOCALAPPDATA%\Pupue\reports\aim-preview.bmp` и открывает его.

`aim_toggle_key: "off"` (или пусто) отключает F2. `aim_hold_keys: "off"` — aim активен всё время, пока включён. Несколько клавиш — через запятую (`"lmb,rmb"`). Имена как в `hotkeys.rs` (`lmb`, `rmb`, `mmb`, `xbutton1`, `xbutton2`, `f1`..`f24`, `ctrl+shift+x`, ...); неизвестные значения дают предупреждение и игнорируются.

## Конфиг (все поля опциональны; старые профили получают defaults)

| Поле | По умолчанию | Назначение |
| --- | --- | --- |
| `aim_enabled` | `false` | Разрешение наведения. Требует firmware 8 + `CAP_AIM_MOVE`. |
| `aim_hold_keys` | `"rmb"` | Удержание для наведения; `off` = всегда. |
| `aim_toggle_key` | `"f2"` | Переключатель aim+recoil; `off` = выключен. |
| `aim_speed` | `1.0` | Множитель смещения к цели. |
| `aim_smoothing_factor` | `0.0` | 0..1; внутри `k = 1 - factor/1.25`. |
| `aim_y_speed_multiplier` | `1.0` | Множитель вертикали. |
| `aim_height` | `0.5` | Точка прицеливания по высоте bbox: `y + h*(1-aim_height)`. |
| `aim_capture_fov_x/y` | `256` | Размер захватываемой области вокруг центра. |
| `aim_fov_x/y` | `256` | Допустимое отклонение aim point от центра (px). |
| `aim_max_fps` | `60` | Лимит частоты aim-кадра; интервал `1000 // fps + 1` мс. |
| `aim_screen_center_offset` | `0` | Сдвиг центра FOV по Y (положительное — вверх). |
| `aim_group_x/y` | `3` | Ядро dilation (3×3, 5 итераций → 11×11). |
| `aim_lower_color` | `[58,210,80]` | Нижняя граница HSV OpenCV (H 0..179, S/V 0..255). Массив или `"H,S,V"`. |
| `aim_upper_color` | `[63,255,255]` | Верхняя граница HSV. |
| `aim_recoil_enabled` | `false` | Отдельный переключатель отдачи. |
| `aim_recoil_mode` | `"move"` | `move` (добавлять к движению) или `offset` (сдвигать область захвата). |
| `aim_recoil_x/y` | `0.0` | Скорость компенсации (px/s). |
| `aim_recoil_max_offset` | `100` | Предел offset-режима; offset клампится `0..=max_offset`. |
| `aim_recoil_recover` | `0.0` | Скорость возврата offset при отпущенной ЛКМ. |

`config::validate` нормализует HSV (кламп + предупреждения), проверяет инвертированные диапазоны (детектор не поддерживает wrap-around hue) и неизвестные aim-хоткеи. AIM-поля входят в печать v5; невалидная печать блокирует запись и обычный `save()`, `--seal-config` — явный repair. `--enable-aim` отказывает при невалидной печати (раньше молча пересчитывал).

## Протокол, числа и безопасность

- `CMD_AIM_MOVE = 0x0F`: payload — `int16 LE dx,dy`. Один тик — максимум одно движение. Хост и прошивка ограничивают каждую ось ±512 counts; хост не отправляет больше и не переносит целую часть сверх лимита (следующий target offset уже отражает фактическое перемещение), но считает `saturated_ticks`/`AimTick.saturated`. Целые counts сверх лимита теряются осознанно; дробный remainder сохраняется.
- `CAP_AIM_MOVE (1<<7)`; `FIRMWARE_VERSION=8`. Flood cap 400/s (uint16 counter): 60-75 Hz aim + до 50 Hz trigger refresh + stats/noise остаются с запасом. `CMD_AIM_MOVE` проходит ту же MAC/nonce/sequence/flood-проверку; он добавляется в общий `pendX/pendY` и `flushMoves()`/`Mouse.move()`.
- Хост отправляет `aim_move` только при `aim_enabled && aim_state && hold` (или `recoil_enabled && aim_state` для отдачи) и только при связи/`CAP_AIM_MOVE`. `aim_enabled=false` и `recoil_enabled=false` отключают отправку и захват; `aim_state=false` (F2) выключает оба. Ошибки capability возвращаются без движения.
- Захват FOV переоткрывается по `EnvEvent::Resume`/`Display` (`AimRuntime::on_display_change`), motion сбрасывается. При паузе/потере связи/неподтверждённом STOP хост закрывает link (fail-closed), не продолжает тикать aim; `CMD_TRIGGER_STOP` в прошивке по-прежнему относится к trigger-подсистеме, а не является отдельным latch для aim — штатный хост не шлёт `CMD_AIM_MOVE` в паузе.
- Никаких WinAPI `SendInput`/`mouse_event`, Interception или сокетов для движения. `--aim-bench`/`--aim-preview` не открывают HID и не отправляют команд. `AimRuntime::tick` с `link=None` — dry-run.
- `--aim-bench --json` печатает `PUPUE_AIM_BENCH`: duration, fov, max_fps, frames, targets, moves_offline (0), frame_ms p50/p95/p99/max, last_error. `PUPUE_CAPTURE`/отчёт содержат блок `aim`: frames/targets/moves_sent/saturated/enabled/motion_armed/has_target/last_error.

## Проверки и ограничения

- Алгоритм: 24 теста `aim.rs` (HSV vs OpenCV, dilation, компоненты, FOV inclusive, FOV-first, smoothing/remainder, ±512 cap, recoil clamp), 7 тестов `aim_runtime.rs` (F2, recoil-only, lost target, display reopen, BMP header), тесты config/CSV seal, сборка MSI/ZIP/manifest.
- `--aim-bench --seconds 1 --json` на релизе 4.1.0 (эта машина, 256×256, 60 fps limit): 57 кадров (~56.98/s), frame_ms p50 6.34 / p95 9.57 / p99 10.10, errors=0. Это замер текущей машины, не гарантия для игры/другого ПК.
- ГЛАВНОЕ: **аппаратный aim на v8 не проверялся**. Реальный флеш v8 подтверждён 26.12.2026 (`flash.log`: `result ok port=COM11`; `--board-status`: firmware 8/build 26969, `CAP_AIM_MOVE`, `eeprom_ok=true`). Не проверены движение через `CMD_AIM_MOVE`, F2/пауза/STOP-veto/подключение-переподключение и 24-часовой soak. Перед использованием/релизом пройдите 8-шаговую матрицу в [QA-4.1.0.md](QA-4.1.0.md).
- Ограничения качества: HSV без многоцветовых диапазонов и без гистерезиса/трекинга; выбор цели независим от HUD/игровых зон; чувствительность не калибруется в counts per pixel; один FOV-захват + один триггер-захват (не объединены в один кадр); точность зависит от разрешения, HDR/масштаба и HSV-диапазона. Это не нейросетевой детектор.
- Control Center не является полноценным редактором всех полей: 36 Trigger/Aim полей; остальные — через JSON. Тёмная тема окна не форсируется. Live UI-тест проверяет геометрию/сценарии Win32-сообщениями, не физическими кликами.
