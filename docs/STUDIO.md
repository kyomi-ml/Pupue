# Silune Studio

[Русский](#ru) · [English](#en)

<a id="ru"></a>
## Запись экрана и звука

Откройте **Silune Studio** в меню «Пуск». В работающей Silune та же команда доступна в трее и по кнопке **Studio** в верхней части редактора. Можно запустить `Silune.exe --studio` отдельно. Для записи не нужны плата, учётная запись или сеть.

<p align="center"><img src="../media/studio-ru.png" width="440" alt="Панель Silune Studio с выбором источника, качества и звука"></p>

1. В строке **Источник** выберите экран или отдельное окно. Экран включает видимые уведомления и другие открытые программы. Для приватной записи выберите окно. Его закрытие завершает запись. Рабочий стол не подставляется на место закрытого окна.
2. В **Качестве** выберите профиль. Начните с 1080p60 на GPU. Для слабой системы доступны 720p30 и 1080p30. Курсор включается в этом же меню. При отсутствии аппаратного H.264 можно явно выбрать 720p30 на CPU. Этот режим нагружает процессор.
3. **Звук** и **Микрофон** изначально выключены. Выберите нужные источники. Прочитайте раздел о дорожках ниже перед записью разговора.
4. Проверьте папку внизу панели. Исходная папка находится в «Видео» под именем Silune. Выберите локальный диск с запасом места. При 20 Мбит/с планируйте примерно 9 ГБ на час видео плюс аудио. Размер зависит от содержимого.
5. Нажмите **Начать запись**. Обычное сворачивание оставляет запись активной. Пауза освобождает источник видео и останавливает аудио. Продолжение исключает промежуток паузы из времени фильма. Остановите запись и дождитесь сообщения о сохранении. Кнопка с папкой открывает каталог. Закрытие панели завершает текущую запись.

**Чтобы проверить без захвата экрана**, нажмите **Lab** в панели записи. Создаётся шестисекундный ролик с синтетическим видео и тремя различимыми сигналами. Ничего не воспроизводится в колонках. Готовый файл содержит звук. Перед его просмотром проверьте громкость. В редакторе устройств остаётся отдельный Silune Lab с тестом мыши.

### Как устроены аудиодорожки

| Выбор | Что попадает в MP4 |
| --- | --- |
| Звук и микрофон выключены | Только видео |
| Только приложение | Звук процесса выбранного окна и его дочерних процессов |
| Системный звук | Всё, что выводится на выбранное по умолчанию устройство, включая уведомления |
| Системный звук + микрофон | 1. Микс, 2. Системный звук, 3. Микрофон |
| Приложение + остальное + микрофон | 1. Микс, 2. Приложение, 3. Остальные программы, 4. Микрофон |

При одном источнике создаётся одна AAC-дорожка. При нескольких Silune автоматически сохраняет микс первым и каждый вход отдельно. Редактору нужны либо отдельные входы, либо микс. Если проигрывать всё одновременно, звук удвоится. В режиме «Приложение + остальное» вторая группа исключает дерево выбранного процесса, но включает звуки других приложений. Для записи одной игры без фоновых разговоров выберите «Только приложение». Окна одного процесса не имеют независимого звука.

При смене окна выбор звука приложения сбрасывается. После перезапуска заново выбираются источник и разрешения на звук. Папка и профиль качества сохраняются в `capture-v1.json` рядом с пользовательскими настройками. Заголовки окон, аудио и кадры не записываются в этот файл. Обрыв устройства оставляет тишину на его дорожке. Подключите устройство и начните новый сеанс.

### Совместимость и восстановление

Рекомендуется Windows 11 x64 с поддержкой Direct3D 11, Windows Graphics Capture и Media Foundation. Для [аудио приложения](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) нужна сборка Windows от 20348. Используются системные H.264 и AAC, SDR и 48 кГц. Защищённые или свёрнутые окна могут не выдавать кадры. Если GPU не проходит проверку, выберите меньший профиль или CPU. Если запись без звука работает, проверьте выбранное устройство и разрешения Windows на микрофон.

Во время записи создаётся `.mp4.partial`. Нормальное завершение публикует файл с расширением `.mp4` только после записи хвоста. Приложение не заменяет уже существующий ролик. При аварийном завершении сохраните копию исходного partial. В нём могут остаться целые фрагменты. Не удаляйте оригинал до проверки восстановленного видео. Если повреждение случилось до первой ключевой картинки, восстановить видео может быть невозможно.

<a id="en"></a>
## Recording on Windows

Open **Silune Studio** from Start, the tray, the **Studio** button in the device editor, or `Silune.exe --studio`. The recorder works offline with no device or account.

<p align="center"><img src="../media/studio-en.png" width="440" alt="Silune Studio with source, quality and sound controls"></p>

1. Choose a display or window. A display includes visible notifications. Window capture stops when the selected window closes.
2. Choose a GPU profile and whether to include the pointer. The 720p30 CPU profile is an explicit fallback when hardware encoding fails.
3. Enable audio and microphone only when needed. **Application only** includes child processes. **Application + other audio** records other applications separately and excludes the selected process tree from that background track. A single process may own multiple windows. **System audio** includes all sounds on the default output. Application audio requires Windows build 20348 or later.
4. Choose a local folder, then **Start recording**. Minimize to keep recording. Pause and resume exclude the paused interval. Stop and wait for confirmation. Closing the panel finalizes the recording. The folder button opens the output directory.
5. **Lab** writes six seconds of synthetic video and audio without accessing the screen, microphone or speakers. The file itself contains audible reference signals.

The default location is Silune under Videos. Plan for about 9 GB per hour of video at 20 Mbps, plus audio. Every enabled input is recorded as stereo AAC at 48 kHz. With two or more inputs, track one is the playback mix, followed by isolated inputs. In an editor mute the mix when using the individual tracks. Disconnected devices leave silence in their original track. Restart recording to reconnect them. Source and audio selection reset on restart. The folder and quality preset persist separately from device settings.

Use Windows 11 x64 with Direct3D 11, Windows Graphics Capture and Media Foundation. The current profiles use SDR H.264. Protected and minimized windows may stop delivering frames. A recording in progress has a `.mp4.partial` suffix. After a crash, keep the original and attempt recovery from a copy. Fragments completed before an interruption can survive. An interruption before the first keyframe can leave nothing recoverable.
