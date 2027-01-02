# Silune 1.0.5

[Русский](#ru) · [English](#en)

<a id="ru"></a>
## Запись, повтор и клипы

1. В **Записи** нажмите **Выбрать источник**. Выберите окно игры или дисплей в разделе **Экран · Авто**. Нажмите **Показать кадр**, чтобы проверить границы. На записи всего экрана могут оказаться уведомления.
2. В блоке **Аудио** выберите звук. Для окна есть вариант **Приложение и остальной звук** с раздельными дорожками. Микрофон включается отдельно. При смене окна проверьте звук ещё раз.
3. Нажмите **Начать запись**. Рядом с кнопкой **Остановить** появится пауза. После остановки дождитесь завершения файла и откройте **Клипы**.

### Сохранить последние две минуты

1. В разделе **Мгновенный повтор** включите **Буфер в ОЗУ**. Для двух минут укажите **120 секунд**. Если повтор уже настроен, Silune сохранит выбранную длительность. Старый вариант «SSD» автоматически переходит на ОЗУ.
2. Для одних клипов оставьте **Также сохранять весь сеанс** выключенным. Включайте эту опцию, только если хотите дополнительно записывать весь матч на диск. Нажмите **Применить**, затем один раз **Запустить буфер**.
3. После нужного момента нажмите **Сохранить повтор** или используйте свою горячую клавишу. Если выбрано удержание, дождитесь установленного порога. Сохранить можно и первые несколько секунд.

Когда счётчик дойдёт до **02:00**, буфер продолжит работать. Новые кадры заменяют самые старые. Клип начинается с ближайшего предшествующего ключевого кадра. Поэтому он может быть чуть длиннее двух минут. Сохраняйте ещё один повтор после завершения предыдущего. Остановка буфера и выход из Silune удаляют несохранённые кадры.

Silune хранит сжатое видео и звук в оперативной памяти. Файлы клипа и меток появляются на диске только при сохранении. Если в папке нет места, освободите его и повторите сохранение, пока нужный момент ещё в буфере. Доступная история может стать короче при нехватке памяти. Ориентируйтесь на счётчик. Если памяти регулярно не хватает, уменьшите битрейт в разделе **Качество** или сократите длину повтора.

В **Настройки → Горячие клавиши** можно назначить на одну комбинацию короткое нажатие и удержание с порогом в миллисекундах. Длительность клипа должна помещаться в выбранный буфер.

![Сохранение повтора в окне Silune](../media/recording-replay-ru.png)

<a id="notice-ru"></a>
### Уведомления и звук

Когда Silune принимает команду, кнопка **Сохранить повтор** меняется на **Сохранение…**. Если запись клипа занимает больше 0,75 секунды, во время игры появляется тихая плашка. Она обновится после завершения. Пока файл записывается, буфер продолжает работать.

После успешного сохранения появится сообщение **Повтор сохранён** или **Запись сохранена**. Если активно окно Silune, сообщение видно в нём. Во время игры на мониторе активного окна появится плашка в правом верхнем углу. Она исчезнет через 2,1 секунды, не перехватывая фокус и клики.

В **Настройки → Персонализация** отключите **Уведомления о сохранении**, чтобы скрыть сообщения. Чтобы отключить только звук, установите **Звук сохранения, %** на **0** и нажмите **Применить**. Если громкость ещё не задавали, она составляет 10%. Silune сохраняет ранее выбранный уровень, включая 0.

Если Windows не позволяет показать плашку, Silune попробует отправить уведомление из трея. В эксклюзивном полноэкранном режиме игры сообщение может быть не видно. Проверьте появление файла в **Клипах**. Silune просит Windows исключить плашку из захвата. Сторонние программы записи могут включить её в видео.

<a id="tray-ru"></a>
### Меню Silune в трее

Щёлкните правой кнопкой мыши по значку Silune рядом с часами. Если значка нет, раскройте список скрытых значков на панели задач.

- Первая строка показывает состояние Silune. Выберите её или щёлкните левой кнопкой мыши по значку в трее, чтобы открыть главное окно.
- **Сохранить повтор** сохраняет клип прямо из меню. Если команды нет, запустите буфер и дождитесь первых кадров. Если уже сохраняется другой повтор, дождитесь завершения и снова откройте меню.
- **Остановить и выйти** завершает работу Silune. Сначала сохраните нужный фрагмент и дождитесь окончания записи файла. При выходе несохранённые кадры из буфера пропадут.

Меню использует стандартные команды Windows и тёмное оформление. При высокой контрастности или недоступности тёмного оформления Windows использует системные цвета.

### Просмотреть клип или убрать его из библиотеки

Откройте **Клипы** и нажмите на миниатюру. Видео начнёт воспроизводиться без звука. Нажмите **Включить звук**, чтобы проверить аудио. Громкость исходной записи при этом не меняется.

Если первые кадры чёрные, Silune попробует найти изображение чуть дальше для миниатюры. При длинном затемнении миниатюра может остаться чёрной. Переместите ползунок к середине видео. Если изображения по-прежнему нет, проверьте исходный файл в другом проигрывателе.

Нажмите значок корзины **Убрать из библиотеки** на карточке. Файл останется в своей папке. Чтобы вернуть клип, откройте **Клипы → Корзина** и нажмите **Восстановить**. Отдельная команда **Удалить файл навсегда** доступна только для некоторых повторов и удаляет сам файл.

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

### Диагностика

Быстро нажмите **Настройки** десять раз. Для проверки записи без захвата рабочего стола и микрофона выберите **Silune Lab → Проверить запись**. Silune использует демонстрационное изображение.

<a id="board-ru"></a>
#### Если у вас есть плата

В настройках разработчика включите **Показывать раздел «Триггер»**. Для записи видео эта опция не нужна.

1. Откройте **Триггер → Проверить триггер**. Кнопка **Проверить подключение** один раз считывает состояние платы. После ответа проверьте статус рядом с кнопкой.
2. Для теста пикселя включите **Запускать сеанс платы вместе с Silune** и перезапустите приложение с подключённой платой. Сначала примените или отмените правки профиля.
3. Вернитесь в **Проверить триггер**. В активном сеансе нажмите **Запустить проверку**. Удерживайте XButton 2 на светлом поле до подсказки об отпускании. Не нажимайте левую кнопку. Для отмены нажмите Esc. В результате видны время первого клика и ложные срабатывания.

В **Триггер → Диагностика → Перепрошить плату** можно проверить состав комплекта. В Windows-версии 1.0.5 нет образа и программы записи. Проверка не меняет прошивку или USB-идентификаторы.

### После обновления

Папка профиля остаётся в `%LOCALAPPDATA%\Pupue`. Перед установкой остановите запись, выйдите из Silune через трей и сохраните личную копию этой папки. Видео из других папок скопируйте отдельно. Номер Windows Installer для 1.0.5 — 8.2.5.

У MSI нет подписи издателя Authenticode. Перед установкой [проверьте загрузку](../README.md#verify). Старые настройки скрытых функций сохраняются. Установка не регистрирует и не удаляет виртуальную камеру. Компонент остаётся экспериментальным. На Windows Server запуск камеры ранее завершался ошибкой `0x80070005`.

<a id="en"></a>
## Recording, replay and clips

1. In **Recording**, select **Choose a source**. Pick a game window or a screen under **Display · Auto**. Use **Preview frame** to check the area. Display capture can include notifications.
2. Choose audio in **Audio**. For a window, **App and other audio** separates the application and the rest of the system audio. Enable your microphone separately. Check audio again after changing windows.
3. Select **Start recording**. Pause appears next to **Stop**. Stop the recording, wait for the file to finish and open **Clips**.

### Save the last two minutes

1. In **Instant replay**, enable **Replay in RAM**. Set **120 seconds** for a two-minute replay. Upgrades keep your duration and automatically move old SSD settings to RAM.
2. For clips only, leave **Also save the full session** off. Enable it only if you also want a continuous recording on disk. Select **Apply**, then **Start buffer** once.
3. After a highlight, click **Save replay** or use your shortcut. For a hold binding, keep the keys down for the configured duration. You can save the first few seconds too.

When the counter reaches **02:00**, the buffer keeps running. New frames replace the oldest ones. The clip starts on the preceding keyframe, so it can be slightly longer than two minutes. Once the current save finishes, you can save another replay. Stopping the buffer or quitting Silune discards unsaved footage.

Silune keeps compressed video and sound in memory. It writes the clip and its metadata to disk when you save. If the destination is full, free some space and try again while the moment is still in the buffer. Low memory can shorten the available history. Check the counter for the actual duration. If this happens often, lower the bitrate under **Quality** or shorten the replay.

Use **Settings → Shortcuts** to assign a press and a hold to the same combination. Set the hold threshold in milliseconds. The requested clip length must fit the buffer.

![Saving a replay in Silune](../media/recording-replay-en.png)

<a id="notice-en"></a>
### Save notifications and sound

When you request a clip, **Save replay** changes to **Saving…**. For saves lasting longer than 0.75 seconds, a silent message appears over the game. It updates when the file is ready. The buffer keeps running throughout the save.

After a successful save, Silune shows **Replay saved** or **Recording saved**. When Silune is in the foreground, the message appears in the main window. During a game it appears in the upper-right corner of the active display for 2.1 seconds. It keeps focus on your game and lets clicks pass through.

In **Settings → Personalisation**, turn off **Save notifications** to hide these messages. To mute just the sound, set **Save sound, %** to **0** and select **Apply**. The default volume is 10%. Silune respects an existing volume setting, including 0.

If Windows prevents Silune from displaying the message, Silune tries a system tray notification. Games running in exclusive fullscreen may hide the message. Check **Clips** for your file. Silune asks Windows to exclude the notification from capture. Other recording apps may capture it.

<a id="tray-en"></a>
### Silune in the system tray

Right-click the Silune icon near the clock. If you can't see it, expand the hidden icons on the taskbar.

- The first item shows Silune’s current status. Select it or left-click the tray icon to open the main window.
- **Save replay** saves a clip directly from the menu. If the command is missing, start the buffer and wait for the first frames. If a replay is already saving, wait for it to finish and reopen the menu.
- **Stop and exit** closes Silune. Save any footage you want to keep and wait for the file to finish writing first. Quitting discards unsaved frames in the buffer.

Silune uses a native dark Windows menu. With high contrast enabled or dark menus unavailable, Windows uses the system colors.

### Watch a clip or remove it from the library

Open **Clips** and select a thumbnail. Playback starts muted. Choose **Unmute** to listen. This leaves the original audio unchanged.

If a video opens on black, Silune looks a little further ahead for a thumbnail. A long fade can still produce a black thumbnail. Seek to the middle of the clip. If the picture stays black, check the original file in another player.

Choose the trash icon **Remove from library** on a clip card. The file stays in its original folder. To bring the clip back, open **Clips → Trash** and select **Restore**. The separate **Permanently delete file** command is available for eligible replays and deletes the file from disk.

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

### Diagnostics

Click **Settings** ten times in quick succession. Choose **Silune Lab → Test recording** to record synthetic frames without capturing your desktop or microphone.

<a id="board-en"></a>
#### If you use a board

In developer settings, enable **Show Trigger section**. Recording works with this option off.

1. Go to **Trigger → Test trigger**. **Check connection** reads the board status once. Look for the result next to the button.
2. For the pixel test, enable **Start a device session with Silune** and restart the app with your board connected. Apply or discard pending profile edits.
3. Return to **Test trigger**. In the active session, select **Start test**. Hold XButton 2 on the light pad until prompted to release it. Avoid left-clicking. Press Esc to cancel. The results show first-click timing and false clicks.

Under **Trigger → Diagnostics → Reflash board**, you can check the package contents. Silune 1.0.5 for Windows includes neither a firmware image nor a programmer. This check leaves the firmware and USB identifiers unchanged.

### Upgrading

The profile stays in `%LOCALAPPDATA%\Pupue`. Stop recording, exit Silune from the tray and keep a private copy of that folder before installing. Copy videos stored elsewhere separately. Windows Installer reports version 8.2.5 for this release.

This MSI has no Authenticode publisher signature. [Verify the download](../README.en.md#verify) before installing. Preferences for hidden features stay on disk. Setup neither registers nor removes the experimental virtual camera. Windows Server previously denied camera startup with `0x80070005`.
