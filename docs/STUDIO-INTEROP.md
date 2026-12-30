# Silune · OBS и цветовые фильтры / OBS and colour filters

[Руководство](STUDIO.md#ru) · [Guide](STUDIO.md#en) · [OBS](#obs) · [WebSocket](#ws) · [JSON](#filters)

Список ниже относится к Silune 1.0.0. Импорт и локальное управление работают независимо. Чтобы перенести сцену, не нужно включать сервер. Сохраните копию исходной коллекции и связанных файлов.

This reference covers Silune 1.0.0. Import works with local control turned off. Keep a copy of the original collection and its media.

<a id="obs"></a>
## Импорт / Import

В «Сценах» нажмите название коллекции → «Импорт из OBS». Вставьте полный путь к локальному файлу. Проверьте результат перед применением. Пропущенный слой может открыть часть кадра, которую закрывала маска. Сначала посмотрите предпросмотр. Импорт не включает запись или эфир.

In Scenes, open the collection name → Import from OBS. Enter the full path to a local file and review the result. A skipped mask may expose underlying content. Check the preview before recording. Import alone starts no capture or stream.

| Данные OBS / OBS data | Результат / Result |
| --- | --- |
| [Collection](https://obsproject.com/kb/scene-collections) · JSON, UTF-8 ≤ 2 MiB | Новая коллекция с порядком сцен и ссылками между ними. Existing collections remain intact. Imported scenes get new IDs. |
| [Profile](https://obsproject.com/kb/profiles) · `basic.ini`, UTF-8 ≤ 256 KiB | Размер вывода или базовый размер, целое число кадров/с, битрейт простого режима. Fractional rates are rounded. Advanced output keeps the Silune bitrate. Encoder, GPU, directory, keys and audio stay unchanged. |
| `scene`, `group` | Вложенные сцены, видимость и блокировка, группы с сохранёнными резервными слоями. Groups use OBS flattened backup items. Cycles, ambiguous IDs and oversized graphs reject the whole import. |
| `color_source`, `text_gdiplus`, `text_ft2_source` | Цвет, встроенный текст и его размер. Font family, styling and text read from a file require manual setup. |
| `image_source`, `slideshow`, `ffmpeg_source` | Ссылки на локальные изображения и MP4. Linked paths only. Keep the files in place. Video layers are silent. |
| `game_capture`, `monitor_capture`, `window_capture`, `display_capture`, `browser_source` | Привяжите окно или дисплей вручную. Select a current window or display. Browser sources use an open browser window. No URLs or game hooks are imported. |
| Положение и размер / Transform | Положение, угол, отражение и обрезка. Scale and bounds use the dimensions in the export. Missing dimensions, complex bounds and fractional rotations can produce approximate results. |
| Остальное / Other | Устройства, микшер, переходы, горячие клавиши и фильтры настройте в Silune. Recreate device bindings, audio routing, transitions, shortcuts and filters. Plugin binaries, scripts, credentials and service settings are never loaded. |

В отчёте отдельно учитываются источники и их размещения. Один неподдерживаемый источник с двумя размещениями может дать три пропуска. Метка приблизительного переноса означает, что геометрию или частоту кадров следует перепроверить.

The report counts skipped definitions and skipped placements independently. A missing source used twice may produce three omissions. Review estimated geometry or frame rate. A book supports up to 16 collections with up to 32 scenes, 96 sources and 64 layers per scene. A single import accepts up to 128 distinct local media files. The saved book is limited to 2 MiB.

<a id="ws"></a>
## Локальный клиент / Local client

Откройте настройки → «Локальное управление · WebSocket». Задайте порт от 1024 до 65535 и уникальный пароль на сеанс длиной 12–128 байт в UTF-8. Не используйте ключ эфира как пароль. Укажите в клиенте адрес `127.0.0.1`, тот же порт и пароль. Подключиться может один клиент на этом ПК. По умолчанию ему доступны только состояния. «Отключить управление» закрывает соединение. После выхода разрешения и пароль сбрасываются.

Open Settings → Local control · WebSocket. Pick a port from 1024 to 65535 and a unique session password of 12–128 UTF-8 bytes. Connect one desktop client to `ws://127.0.0.1:<port>`. Never reuse a streaming key. The server accepts [obs-websocket 5](https://github.com/obsproject/obs-websocket/blob/master/docs/generated/protocol.md) JSON RPC 1 with challenge authentication. The listener is disabled by default and closes on revocation or exit. No network-wide listening or forwarding is required.

| Разрешение / Permission | Requests |
| --- | --- |
| Только статус / Status | `GetVersion`, `GetRecordStatus`, `GetStreamStatus`, `GetReplayBufferStatus` |
| Управление записью / Recording | `StartRecord`, `StopRecord`, `ToggleRecord`, `PauseRecord`, `ResumeRecord`, `ToggleRecordPause`, `SaveReplayBuffer`, `CreateRecordChapter` |
| Управление сценами / Scenes | `GetSceneList`, `GetCurrentProgramScene`, `GetCurrentPreviewScene`, `SetCurrentProgramScene` |

- Сначала вручную выберите источник или сцену. Разрешение записи позволяет стартовать без дополнительного запроса. Для повтора заранее включите буфер. Сменить сцену можно при активной ручной записи со сценами. Начало и завершение эфира доступны в Silune. При работающей виртуальной камере или во время эфира запускайте, приостанавливайте и завершайте запись в самой Silune.
- Клиент с доступом к сценам видит их названия. Смена активной сцены может сразу попасть в эфир и виртуальную камеру. Используйте отдельное разрешение только для доверенного клиента.
- First select a source or scene in Silune. A recording grant allows recording without another local prompt. Set up replay before saving a clip. Open the collection before querying scenes. Scene changes cut to a preconfigured scene by UUID or unique name during an active manual scene session. While the virtual camera or stream is active, use Silune itself to start, pause or stop recording.
- A client with scene access can read scene names. Its changes to the active scene can reach a live stream and virtual camera. Grant that permission only to a trusted client.
- A chapter is an unnamed local marker. Stop replies omit the file path. The endpoint does not expose media, source URLs, service keys, file management, batches, event feeds or remote streaming control. Use distinct request IDs. The last 64 mutation IDs are retained for the connection.
- Tested with a local WebSocket client and status requests from [obsws-python](https://pypi.org/project/obsws-python/) 1.8.1. Clients that require other requests, event delivery or a running OBS instance may not work.

<a id="filters"></a>
## Фильтры Silune / Silune filters

Сохраните пример как `silver.json` в UTF-8. У исходного слоя откройте «Фильтры слоя» → LUT. Вставьте путь к JSON, нажмите «Загрузить фильтр», настройте интенсивность и примените изменения. Проверьте черновик. Для замены фильтра загрузите другой JSON. Для удаления нажмите на строку с именем фильтра и примените изменения.

Save the example as `silver.json` in UTF-8. On a source layer, open Layer filters → LUT. Paste the path into the Silune filter field, select Load filter, adjust strength and apply. Check the draft before taking it live. A filter replaces the layer’s file LUT. Remove it with the trash icon next to its name.

```json
{
  "version": 1,
  "name": "Silver",
  "operations": [
    { "kind": "saturation", "factor": 0.18 },
    { "kind": "curve", "values": [0.02, 0.19, 0.50, 0.82, 0.98] },
    { "kind": "gamma", "rgb": [1.0, 1.01, 1.03] }
  ]
}
```

| Operation | Parameters | Meaning |
| --- | --- | --- |
| `exposure` | `stops` −5…5 | Multiply channels by 2 raised to this power |
| `gamma` | `rgb` · 3 numbers, 0.1…8 | Per-channel gamma |
| `saturation` | `factor` 0…4 | 0 gives grayscale, 1 keeps the original |
| `matrix` | `rows` · 3 arrays of 4 numbers, −4…4 | Each row is a weighted RGB sum plus an offset |
| `duotone` | `shadows` and `lights` · RGB triples, `mix` · scalar, all 0…1 | Map luminance between two colours and blend |
| `curve` | `values` · 5 numbers, 0…1 | Linear interpolation through five equally spaced knots |

Порядок операций важен. Ограничения — до 32 КиБ, 1–16 операций, до 64 символов в названии. Процесс подготовки получает только байты описания. Результат хранится в сцене. После загрузки исходный JSON можно перенести. Для обычной таблицы `.cube` сохраните исходный файл по тому же пути.

Operations run in order with each channel clamped to 0…1 after each step. The JSON file is limited to 32 KiB, 1–16 operations and a 64-character name. An isolated Rust process in a Windows job receives only the description bytes and builds a 17×17×17 colour table. It accepts no executable code. The scene stores the result, so the JSON is no longer required. Standard `.cube` tables remain linked files. Use at most eight distinct active tables per composition.
