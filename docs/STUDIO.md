# Запись в Silune · Recording in Silune

[Русский](#ru) · [English](#en)

<a id="ru"></a>
## Запись экрана и звука

Откройте **Silune** в меню «Пуск» и выберите **Запись** в боковом меню. Начиная с 0.8.1 все настройки, запись и проверки находятся в одном окне. Для записи не нужны плата, учётная запись или сеть.

<p align="center"><img src="../media/studio-ru.png" width="832" alt="Раздел «Запись» с выбором источника, качества и звука"></p>

1. В строке **Источник** выберите экран или отдельное окно. Экран включает видимые уведомления и другие открытые программы. Для приватной записи выберите окно. Его закрытие завершает запись. Рабочий стол не подставляется на место закрытого окна.
2. В **Качестве** выберите профиль. Начните с 1080p60 на GPU. Для слабой системы доступны 720p30 и 1080p30. Включите **Показывать курсор**, если в видео нужен указатель. При отсутствии аппаратного H.264 можно явно выбрать 720p30 на CPU. Этот режим нагружает процессор.
3. **Звук** и **Микрофон** изначально выключены. Выберите нужные источники. Прочитайте раздел о дорожках ниже перед записью разговора.
4. В разделе **Папка записи** проверьте путь для сохранения. Исходная папка находится в «Видео» под именем Silune. Выберите локальный диск с запасом места. При 20 Мбит/с планируйте примерно 9 ГБ на час видео плюс аудио. Размер зависит от содержимого.
5. Нажмите **Начать запись**. Обычное сворачивание оставляет запись активной. Пауза освобождает источник видео и останавливает аудио. Продолжение исключает промежуток паузы из времени фильма. Остановите запись и дождитесь сообщения о сохранении. Пока запись идёт, у пункта «Запись» виден индикатор. Переключение между разделами не прерывает запись.

**Чтобы проверить без захвата экрана**, выберите **Silune Lab → Проверить запись**. Создаётся шестисекундный ролик с синтетическим видео и тремя различимыми сигналами. Ничего не воспроизводится в колонках. Готовый файл содержит звук. Перед его просмотром проверьте громкость.

### Область, дисплеи и снимки

После выбора окна или экрана откройте **Область захвата**. Задайте отступы слева и сверху, ширину и высоту в физических пикселях. Координаты отсчитываются от выбранного источника. **Весь источник** сбрасывает рамку. Если окно стало меньше рамки, Studio остановит запись. Область и источник сбрасываются при закрытии приложения.

- Чтобы сменить окно в одном файле, поставьте запись на паузу, выберите новый источник и продолжите. При записи звука приложения доступны только окна того же процесса. Для смены звуковой привязки начните отдельную запись.
- Игра в окне или без рамки выбирается по названию окна. Если игра не отдаёт кадры в эксклюзивном режиме, перейдите в оконный режим. Захват экрана включает всё видимое, в том числе всплывающие сообщения.
- **Все экраны** доступно для двух и более дисплеев, максимум восьми. Порядок и отступы соответствуют расположению в Windows. Пустые участки чёрные. После изменения конфигурации дисплеев проверьте выбор заново.
- Для обычной записи используйте первый вариант дисплея. Дополнительный вариант [DXGI](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api) подходит для одного экрана без поворота. Видимость указателя зависит от драйвера. Для управления видимостью курсора выберите стандартный режим.
- Кнопка с камерой сохраняет выбранную область в PNG с исходным разрешением. Нажмите её до или во время записи. Снимки не запрашивают микрофон.

В меню **Качество** можно задать разрешение, частоту в кадрах в секунду и битрейт в кбит/с. Например, для 20 Мбит/с укажите 20000. Оба размера должны быть чётными. Возможности конкретного кодировщика могут быть ниже предельных значений полей.

### Горячие клавиши

Откройте **Горячие клавиши** внизу раздела «Запись» и выберите **Ctrl + Alt** либо **Ctrl + Shift**. Добавьте к сочетанию **F8** для старта или остановки, **F9** для паузы или продолжения, **F10** для снимка. Клавиши действуют и при свёрнутом окне Silune. Они выключены при первой установке. Если Windows сообщает о конфликте, выберите другой набор. После выхода из Silune все сочетания освобождаются.

### Как устроены аудиодорожки

| Выбор | Что попадает в MP4 |
| --- | --- |
| Звук и микрофон выключены | Только видео |
| Только приложение | Звук процесса выбранного окна и его дочерних процессов |
| Системный звук | Всё, что выводится на выбранное по умолчанию устройство, включая уведомления |
| Системный звук + микрофон | 1. Микс, 2. Системный звук, 3. Микрофон |
| Приложение и остальной звук + микрофон | 1. Микс, 2. Приложение, 3. Остальные программы, 4. Микрофон |

При одном источнике создаётся одна AAC-дорожка. При нескольких Silune автоматически сохраняет микс первым и каждый вход отдельно. Редактору нужны либо отдельные входы, либо микс. Если проигрывать всё одновременно, звук удвоится. В режиме «Приложение и остальной звук» вторая группа исключает дерево выбранного процесса, но включает звуки других приложений. Для записи одной игры без фоновых разговоров выберите «Только приложение». Окна одного процесса не имеют независимого звука.

При смене окна выбор звука приложения сбрасывается. После перезапуска заново выбираются источник и разрешения на звук. Папка и профиль качества сохраняются в `capture-v1.json` рядом с пользовательскими настройками. Заголовки окон, аудио и кадры не записываются в этот файл. Обрыв устройства оставляет тишину на его дорожке. Подключите устройство и начните новый сеанс.

### Совместимость и восстановление

Рекомендуется Windows 11 x64 с поддержкой Direct3D 11, Windows Graphics Capture и Media Foundation. Для [аудио приложения](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) нужна сборка Windows от 20348. Используются системные H.264 и AAC, SDR и 48 кГц. Защищённые или свёрнутые окна могут не выдавать кадры. Если GPU не проходит проверку, выберите меньший профиль или CPU. Если запись без звука работает, проверьте выбранное устройство и разрешения Windows на микрофон.

Во время записи создаётся `.mp4.partial`. Нормальное завершение публикует файл с расширением `.mp4` только после записи хвоста. Приложение не заменяет уже существующий ролик. При аварийном завершении сохраните копию исходного partial. В нём могут остаться целые фрагменты. Не удаляйте оригинал до проверки восстановленного видео. Если повреждение случилось до первой ключевой картинки, восстановить видео может быть невозможно.

<a id="en"></a>
## Recording on Windows

Open **Silune** from Start and select **Recording** in the sidebar. Starting with 0.8.1, recording, preferences and Lab share one window. The recorder works offline with no device or account.

<p align="center"><img src="../media/studio-en.png" width="832" alt="Recording with source, quality and sound controls"></p>

1. Choose a display or window. A display includes visible notifications. Window capture stops when the selected window closes.
2. Choose a GPU profile and whether to include the pointer. The 720p30 CPU profile is an explicit fallback when hardware encoding fails.
3. Enable audio and microphone only when needed. **Application only** includes child processes. **App and other audio** records other applications separately and excludes the selected process tree from that background track. A single process may own multiple windows. **System audio** includes all sounds on the default output. Application audio requires Windows build 20348 or later.
4. Choose a local folder, then **Start recording**. Minimize to keep recording. Pause and resume exclude the paused interval. Stop and wait for confirmation. A dot in the sidebar shows when recording is active. Switching pages keeps it running.
5. **Silune Lab → Test recording** writes six seconds of synthetic video and audio without accessing the screen, microphone or speakers. The file itself contains audible reference signals.

### Regions, displays and shortcuts

After choosing a window or display, select **Capture region**. Enter the left and top offsets, width and height in physical pixels relative to the source. **Entire source** resets the crop. If a smaller window no longer contains your entire crop, recording stops. The camera button saves a native-resolution PNG of the selected area with no audio, before or during a recording.

Pause to switch windows within the same recording. With per-application audio, choose another window in the same process or start a separate recording. Use windowed or borderless mode for games. Exclusive fullscreen support depends on the application. A display capture includes all visible content.

**All displays** combines two to eight screens in their Windows layout. Uncovered gaps stay black. Review the selection after display changes. For a single unrotated display you can explicitly select [DXGI Desktop Duplication](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api). The display driver determines pointer visibility in this mode. Use the standard capture option to control the pointer.

In **Quality**, choose even dimensions, frame rate and bitrate in kbit/s. A value of 20000 means 20 Mbps. Hardware limits vary by encoder. In **Shortcuts**, opt into **Ctrl + Alt** or **Ctrl + Shift** with **F8** to start or stop recording, **F9** to pause or resume and **F10** for a screenshot. Shortcuts stay active while minimized and are released when Silune exits. Choose a different group if another app already uses a key.

The default location is Silune under Videos. Plan for about 9 GB per hour of video at 20 Mbps, plus audio. Every enabled input is recorded as stereo AAC at 48 kHz. With two or more inputs, track one is the playback mix, followed by isolated inputs. In an editor mute the mix when using the individual tracks. Disconnected devices leave silence in their original track. Restart recording to reconnect them. Source and audio selection reset on restart. The folder and quality preset persist separately from device settings.

Use Windows 11 x64 with Direct3D 11, Windows Graphics Capture and Media Foundation. The current profiles use SDR H.264. Protected and minimized windows may stop delivering frames. A recording in progress has a `.mp4.partial` suffix. After a crash, keep the original and attempt recovery from a copy. Fragments completed before an interruption can survive. An interruption before the first keyframe can leave nothing recoverable.
