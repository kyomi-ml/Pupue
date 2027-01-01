# Silune 1.0.2

[Русский](#ru) · [English](#en)

<a id="ru"></a>
## Запись, повтор и клипы

1. В **Записи** нажмите **Выбрать источник**. Выберите окно игры или дисплей в разделе **Экран · Авто**. Нажмите **Показать кадр**, чтобы проверить границы. На записи всего экрана могут оказаться уведомления.
2. В блоке **Аудио** выберите звук. Для окна есть вариант **Приложение и остальной звук** с раздельными дорожками. Микрофон включается отдельно. При смене окна проверьте звук ещё раз.
3. Нажмите **Начать запись**. Рядом с кнопкой **Остановить** появится пауза. После остановки дождитесь завершения файла и откройте **Клипы**.

### Сохранить только последние 30 секунд

Откройте **Мгновенный повтор**. Включите **Хранить последние кадры**, поставьте 30 секунд, оставьте **Сохранять весь сеанс** выключенным и нажмите **Применить**. Нажмите **Запустить буфер**. Когда появятся первые кадры, нажмите **Сохранить повтор**. Остановка буфера удалит несохранённый остаток. Если нужен и полный матч, включите **Сохранять весь сеанс** до начала захвата.

В **Настройки → Горячие клавиши** можно назначить на одну комбинацию короткое нажатие и удержание с порогом в миллисекундах. Длительность клипа должна помещаться в выбранный буфер.

![Сохранение повтора в окне Silune](../media/recording-replay-ru.png)

### Где найти остальные параметры

| Задача | Путь |
| --- | --- |
| Выбрать разрешение и частоту кадров | **Запись → Качество**. Попробуйте 1080p при 60 FPS. Выбор видеокарты, кодека и битрейта доступен в **Дополнительно**. |
| Выбрать область, изменить захват курсора или способ записи | **Запись → Источник → Дополнительно**. Обрезка доступна после выбора источника. |
| Убрать жёлтую рамку | Для одного неповёрнутого SDR-дисплея отключите **Показывать курсор** и выберите **Экран · Авто** или вручную **DXGI**. Для окна используйте **Запросить захват без жёлтой рамки**. Windows может отказать или сохранить индикатор. Перезапустите захват после изменения. |
| Включать повтор при запуске | Укажите один дисплей, выберите только буфер без микрофона и дополнительных входов. В **Источник → Дополнительно** включите **Запомнить экран и способ захвата**, затем **Запускать буфер вместе с Silune**. |
| Найти повторы и большие файлы | **Клипы → Фильтры**. Выберите условия и нажмите **Применить**. |
| Выбрать папку или автоматическую запись игры | **Настройки → Папка записи** или **Правила приложений**. Проверьте путь к игре, прежде чем разрешать запись. |
| Настроить движение, масштаб, звуки или сворачивание | **Настройки → Персонализация**. |

![Настройки Silune](../media/studio-settings-ru.png)

### После обновления

Папка профиля остаётся в `%LOCALAPPDATA%\Pupue`. Перед установкой остановите запись, выйдите из Silune через трей и сохраните личную копию этой папки. Видео из других папок скопируйте отдельно. Номер Windows Installer для 1.0.2 — 8.2.2.

В этой версии нет пунктов эфира, сцен, студийного микшера, виртуальной камеры и удалённого управления. Старые настройки сохранены. Обновление не устанавливает и не удаляет системную камеру. Для диагностики быстро нажмите **Настройки** десять раз и выберите **Silune Lab → Проверить запись**. Тест использует демонстрационное изображение.

<a id="en"></a>
## Recording, replay and clips

1. In **Recording**, select **Choose a source**. Pick a game window or a screen under **Display · Auto**. Use **Preview frame** to check the area. Display capture can include notifications.
2. Choose audio in **Audio**. For a window, **App and other audio** separates the application and the rest of the system audio. Enable your microphone separately. Check audio again after changing windows.
3. Select **Start recording**. Pause appears next to **Stop**. Stop the recording, wait for the file to finish and open **Clips**.

### Save only the last 30 seconds

Open **Instant replay**, enable **Keep recent footage**, set 30 seconds, leave **Save full session** off and choose **Apply**. Select **Start buffer**. When the first frames are available, use **Save replay**. Stopping discards unsaved footage. Enable **Save full session** before capture if you also want the whole match.

Use **Settings → Shortcuts** to assign a press and a hold to the same combination. Set the hold threshold in milliseconds. The requested clip length must fit the buffer.

![Saving a replay in Silune](../media/recording-replay-en.png)

### Find a setting

| Task | Where to go |
| --- | --- |
| Set resolution and frame rate | **Recording → Quality**. Try 1080p at 60 FPS. Open **Advanced** for GPU, codec and bitrate selection. |
| Crop, change cursor capture or choose a capture method | **Recording → Source → Advanced**. Choose a source before cropping. |
| Remove the yellow border | For one unrotated SDR display, turn off **Include cursor** and choose **Display · Auto** or select **DXGI** manually. For a window, try **Request capture without yellow border**. Windows may deny the request or keep the indicator. Restart capture after changing this setting. |
| Start replay on launch | Choose one screen, replay only, no microphone or extra inputs. Under **Source → Advanced**, enable **Remember display and method**, then **Start replay with Silune**. |
| Find replays and large files | Open **Clips → Filters**. Choose options and select **Apply**. |
| Choose an output folder or set automatic recording | Use **Settings → Save folder** or **App rules**. Check the game path before allowing capture. |
| Adjust motion, scale, sounds or minimize behavior | Open **Settings → Personalisation**. |

![Silune settings](../media/studio-settings-en.png)

### Upgrading

The profile stays in `%LOCALAPPDATA%\Pupue`. Stop recording, exit Silune from the tray and keep a private copy of that folder before installing. Copy videos stored elsewhere separately. Windows Installer reports version 8.2.2 for this release.

Broadcasting, scenes, studio mixer, virtual camera and remote controls are absent from this interface. Previous settings stay on disk. The update neither installs nor removes the system camera. For diagnostics, click **Settings** ten times in quick succession, then select **Silune Lab** and run the test recording. It uses synthetic imagery.
