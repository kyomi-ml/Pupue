# Аимбот Unibot в ветке `feature/unibot-aim-assist`

> Экспериментальная ветка. Основной `master` / v4.0.0 остаётся MIT и без аимбота. Эта ветка содержит Rust-порт логики Unibot и поэтому распространяется под **GPL-3.0-or-later**; см. `NOTICE-UNIBOT.md`, `LICENSE` и `LICENSE-MIT-PUPUE.txt`.

## Что перенесено

| Unibot | В этой ветке |
| --- | --- |
| `screen.py`: HSV `inRange`, `dilate` ×5, `findContours`, ближайший контур, `aim_height`, `aim_fov` | `src/aim.rs`: `bgra_to_mask`, `dilate_mask`, `bounding_rects`, `nearest_target`, `detect_target` |
| `cheats.py`: `calculate_aim` (speed, y multiplier, smoothing `k = 1 - factor/1.25`) | `AimController::calculate_aim` / `calculate_aim_with_recoil` |
| `base_mouse.py`: дробный remainder перед `int()` | `AimController::apply_move` + `calculate_aim_with_recoil` |
| Recоil: `move` и `offset`, `recoil_x/y`, `max_offset`, `recover` | `RecoilState::update`, `RecoilSettings`, `aim_recoil_*` |
| Ввод через WinAPI / Interception / serial/socket | **Не используется.** Движение уходит только через `CMD_AIM_MOVE` в прошивку Arduino и `Mouse.move` |
| Debug-окно OpenCV | Не переносилось: UI строго в трее, без окон приложения |
| Triggerbot Unibot | Заменён существующим триггером Pupue (цветовая зона + board-side gate/TTL/click FSM) — он не изменён |
| Rapid-fire Unibot | Используются существующие `trigger_mode`, `max_clicks_per_sec`, `hold_*` и `delay_*` триггера Pupue |

Порт сделан на Rust (не Python), с сохранением формул и диапазонов OpenCV. Исходные файлы Unibot: `src/screen.py`, `src/cheats.py`, `src/mouse/base_mouse.py`, `src/configReader.py`; см. `NOTICE-UNIBOT.md`.

## Как включить

1. Запускайте **новый aim-билд** (в этой ветке: `dist\pupue.exe`, он пересобран из ветки), а не старый `dist\pupue.exe`/ярлык v4.0.0. Прошейте новую прошивку v8 (`pupue.exe --flash` или трей → «Прошивка Leonardo…»); для v8 нужны два RESET-а: сначала вход в bootloader, затем после подтверждения бэкапа — второй. В прошивке есть `CMD_AIM_MOVE` и `CAP_AIM_MOVE`.
2. Включите aim безопасно: `pupue.exe --enable-aim` (сам выставит `aim_enabled=true` и пересчитает печать профиля). Отключить: `pupue.exe --disable-aim`. **Не редактируйте `aim_enabled` в `config.json` вручную** — у профиля есть печать `config_seal`, после ручной правки приложение уходит в capture-only и перестаёт работать с платой. Остальные aim-поля можно менять через JSON только вместе с последующим `pupue.exe --seal-config` (или сначала `--disable-aim`, правка, `--seal-config`).
3. Запустите `pupue.exe` — трей-режим, окон нет. Удерживайте `aim_hold_keys` (по умолчанию `rmb`). `F2` переключает aim on/off; по умолчанию при старте aim on, если `aim_enabled=true`.
4. Если `aim_enabled=true`, а плата на firmware v7 (без `CAP_AIM_MOVE`), запуск завершится ошибкой с подсказкой перепрошить `firmware/`. При `aim_enabled=false` старые v7-платы продолжают работать как раньше.

`aim_toggle_key: "off"` отключает F2. `aim_hold_keys: "off"` (или пусто) означает «aim активен всё время, пока включён». Можно указать несколько клавиш через запятую (`"lmb,rmb"`). Имена клавиш — как в `hotkeys.rs` (`lmb`, `rmb`, `mmb`, `xbutton1`, `xbutton2`, `f1`..`f24`, `ctrl+shift+x`, ...).

## Конфиг (все поля опциональны; старые профили получают значения по умолчанию)

| Поле | По умолчанию | Назначение |
| --- | --- | --- |
| `aim_enabled` | `false` | Мастер-включение аимбота. |
| `aim_hold_keys` | `"rmb"` | Клавиши удержания для наведения (через запятую; `off` = всегда). |
| `aim_toggle_key` | `"f2"` | Моментальный переключатель aim on/off (`off` = отключён). |
| `aim_speed` | `1.0` | Множитель смещения к цели. |
| `aim_smoothing_factor` | `0.0` | 0..1; внутри `k = 1 - factor/1.25` как в Unibot. |
| `aim_y_speed_multiplier` | `1.0` | Доп. множитель вертикали. |
| `aim_height` | `0.5` | Точка прицеливания по высоте bbox: `y + h*(1-aim_height)`. |
| `aim_capture_fov_x/y` | `256` | Размер захватываемой области вокруг центра экрана. |
| `aim_fov_x/y` | `256` | Допустимое отклонение aim point от центра (в пикселях). |
| `aim_max_fps` | `60` | Лимит частоты aim-кадра; фактический интервал `1000 // fps + 1` мс. |
| `aim_screen_center_offset` | `0` | Сдвиг центра FOV по Y (положительное — вверх, как в Unibot). |
| `aim_group_x/y` | `3` | Ядро dilation (3×3, 5 итераций → расширение на 5 px). |
| `aim_lower_color` | `[58,210,80]` | Нижняя граница HSV OpenCV (H 0..179, S/V 0..255). |
| `aim_upper_color` | `[63,255,255]` | Верхняя граница HSV. |
| `aim_recoil_enabled` | `false` | Отдельный тумблер отдачи. |
| `aim_recoil_mode` | `"move"` | `move` (добавлять к движению) или `offset` (сдвигать область захвата). |
| `aim_recoil_x`, `aim_recoil_y` | `0.0` | Скорость компенсации (пиксели/сек). |
| `aim_recoil_max_offset` | `100` | Предел offset-режима. |
| `aim_recoil_recover` | `0.0` | Скорость возврата offset при отпущенной ЛКМ. |

Цвета также принимаются строкой `"58,210,80"`. Конфиг проходит существующую валидацию; неизвестные поля по-прежнему предупреждаются.

## Протокол и безопасность

- `CMD_AIM_MOVE = 0x0F`: payload — `int16 LE dx`, `int16 LE dy` (4 байта). Один кадр — одно относительное движение; хост шлёт не чаще `aim_max_fps`.
- Пакет аутентифицирован существующими MAC/nonce/replay-проверками; flood cap поднят 150→400/с (теперь `cmdCount` — `uint16_t`, иначе cap 400 не сработал бы).
- Прошивка ограничивает каждую ось ±512 за команду и добавляет движение в тот же `pendX/pendY` и `flushMoves()`/`passthroughMoveSplit()`/`Mouse.move()`, что и физическая мышь. Pass-through не блокируется; safe boot / flood lock / STOP обрабатываются как раньше.
- `CMD_AIM_MOVE` не требует включённого цветового триггера: наведение и триггер — независимые подсистемы. Хост вызывает `aim_move` только при `aim_enabled && aim_state && aim_hold_keys` и только при наличии связи/капабилити.
- Никаких WinAPI `SendInput`/`mouse_event`, Interception driver или сетевых сокетов для движения. Курсор двигает только HID-устройство Arduino.
- `aim_enabled=false` полностью выключает aim-захват и отправку; существующий триггер остаётся прежним.
- Проверки: 22 unit-теста в `src/aim.rs`; `--dry-run` smoke с включённым aim: 107 aim-кадров за 2 с, ошибок нет (целей на тестовом экране не было). Аппаратный aim на реальной плате в этом прогоне не проверялся.

## Ограничения

- Нет GUI-настройки aim (строго трей + config.json).
- Нет debug-окна/оверлея (строго трей).
- Нет отдельного Unibot rapid-fire/triggerbot: используется существующий триггер Pupue.
- Требуется прошивка v8; старые v7-платы работают только с `aim_enabled=false`.
- Точность/безопасность HSV-детекции зависит от игры, разрешения, HDR/масштаба и выбранного диапазона; это не нейросетевой детектор.
