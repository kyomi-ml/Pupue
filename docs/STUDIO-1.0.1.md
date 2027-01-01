# Silune 1.0.1

[Русский](#ru) · [English](#en) · [Studio](STUDIO.md) · [GPU](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-GPU-101.md)

<a id="ru"></a>
## Настройте запись под игру

### Как убрать жёлтую рамку

1. Для одного монитора откройте **Запись → Выбрать источник**. Выключите захват курсора, выберите **Экран · Авто** и проверьте границы через **Показать кадр**. В режиме SDR на экране без поворота Silune сначала пробует DXGI. При проблеме на старте возможен переход на Windows Graphics Capture (WGC) для того же монитора.
2. Если рамка осталась, для такого дисплея выберите **DXGI** вручную. Этот режим записывает экран вместе с уведомлениями. Видимость указателя зависит от драйвера. Для записи только одной игры оставьте выбранным её окно.
3. Для окна или WGC используйте **Запросить захват без жёлтой рамки**. Windows может запросить согласие, отказать или сохранить индикатор. Перезапустите захват после изменения настройки. Silune не меняет системные настройки безопасности.

[Условия Windows для снятия рамки](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.isborderrequired) включают разрешение системы и возможность приложения `graphicsCaptureWithoutBorder`. У обычной установки MSI запрос может оказаться недоступен. [DXGI](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api) использует другой способ получения изображения дисплея.

### Повтор сразу после запуска

Один раз выберите дисплей, при необходимости обрежьте его и включите **Запомнить экран и способ захвата** в выборе источника. Включите **Мгновенный повтор** без непрерывной записи. Оставьте звук выключенным либо выберите системный звук, отключите дополнительные входы, микрофон и слои. Вернитесь к выбору источника и включите **Запускать буфер вместе с Silune**.

- Эти два переключателя изначально выключены. Они не добавляют Silune в автозагрузку Windows. Если включили системный звук, в повтор могут попасть звонки и уведомления. Буфер на SSD пишет временные фрагменты на диск.
- После перезапуска проверьте состояние на главной странице. Если экран недоступен, изменились размеры или Windows не даёт однозначно определить монитор, выберите источник и область заново.
- Назначьте сочетание клавиш для сохранения повтора. Сохранить его можно также с главной страницы или из области уведомлений. В настройках оформления можно выбрать сворачивание в область уведомлений и громкость сигнала сохранения. По умолчанию сигнал выключен. Сворачивание оставляет захват активным.

### Автозапись конкретной игры

Откройте **Запись → Правила приложений → Установленные игры**. Silune ищет локальные манифесты Steam и Epic Games. Выберите исполняемый файл самой игры. Если её нет в списке, откройте игру и создайте правило по выбранному окну.

Выберите полную запись, буфер или оба режима. При необходимости включите запуск только в полноэкранном режиме. Разрешите автозапись и, отдельно, звук приложения. Сохраните изменения. Новое правило само по себе захват не запускает. Микрофон не добавляется. Для временного запрета используйте **Исключить из автозаписи**. В разделе **Клипы** ищите записи по названию игры.

### Как уменьшить клип перед отправкой

1. В **Клипах** можно включить **Только повторы** и сортировку **Сначала большие**. Нажмите **Сведения** у нужной записи. В разделе **Компактный MP4** задайте лимит в МБ (1–2000, по умолчанию 10). Один МБ равен 1 000 000 байт.
2. Выберите **Быстро**, **Баланс** или **Качество** и запустите экспорт или **Копировать файл**. Для компактной копии Silune перекодирует исходную запись в H.264 и оставляет только первую аудиодорожку, если она есть. Проверьте этот микс перед отправкой. Если места в лимите мало, сократите ролик или увеличьте лимит. Оригинал сохраняется.
3. При копировании вставьте файл в поддерживающее вложения приложение. В буфер обмена Windows попадает ссылка на локальный файл. В Silune нет автоматической отправки. Дождитесь окончания вставки до следующего копирования. Действие **Скопировать последний повтор** в горячих клавишах берёт уже сохранённый повтор и последние параметры сжатия.
4. Для монтажа выберите **Извлечь все дорожки AAC в M4A**. Получится один аудиофайл с отдельными дорожками без повторного сжатия. В некоторых проигрывателях по умолчанию слышна одна дорожка. Для видео со всеми дорожками используйте обычное сохранение MP4 или MKV.

### Пропуски и нагрузка

В **Запись → Качество** посмотрите примерную потребность в памяти и месте на диске. Для начала используйте 1080p60 и проверьте выбранный адаптер в Lab. Профили 120 и 144 FPS задают цель. Если время кодирования и вывода часто превышает время кадра, снизьте частоту кадров или разрешение. Повторы кадров нормальны для неподвижной картинки. **Опрос WGC с двойной частотой** запрашивает меньший интервал у Windows. Сравните число свежих кадров и нагрузку на одной и той же сцене. [Windows может ограничить частоту](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.minupdateinterval).

В микшере проверяйте тишину, перегрузку и пропуски. Silune пробует восстановить прежнее аудиоустройство, сохраняя место дорожки. Во время обрыва пишется тишина. Дополнительное приложение может восстановиться только при однозначном совпадении файла и сеанса пользователя. Если программа обновилась или открыты две копии, проверьте источник вручную.

<a id="en"></a>
## Recording and sharing

- **Yellow border.** In Recording, pick a single Auto display with the pointer off. For an unrotated SDR display Silune tries DXGI first and may fall back to WGC on that same display at startup. Select DXGI explicitly to stay on that path. The display includes notifications, and the driver controls pointer visibility. To restrict capture to one window use WGC and request borderless capture in the source picker. [Windows controls the indicator](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.isborderrequired) and may deny the request, particularly for a desktop MSI.
- **Start replay with Silune.** Remember one display, method and crop in the source picker. Enable replay without continuous recording, microphone, extra inputs or overlays. Choose silence or system audio, then enable automatic buffering in the picker. Both switches default to off. Windows startup settings stay unchanged. Review the saved source if its identity or dimensions change. SSD replay uses temporary files. Use Home, a shortcut or the tray to save a replay. Minimizing keeps recording active. The replay sound defaults to silent.
- **Games.** Open Recording → App rules. Scan installed Steam and Epic games on demand or select a running window. Confirm the game executable, choose recording, replay or both and optionally restrict the start to full screen. Allow automatic capture and app sound separately, then save. Use exclusion to temporarily block a rule. Search Clips by game name.
- **Small files.** Filter Clips to replays or sort by size. Open clip details and set a decimal MB limit (1–2000, default 10) in Compact MP4. Export or copy an H.264 version of the original with its first audio track, if any. Check the mix before sharing. Increase the limit or shorten the video if needed. Paste the local file into a compatible app before copying another clip. The shortcut uses the latest saved replay and most recent compression settings. No upload is involved. Extract AAC to a single multitrack M4A without re-encoding, or use ordinary MP4/MKV export to preserve all tracks with video.
- **Performance.** Try 1080p60 first and check the adapter in Lab. Compare fresh and repeated frames, encoding and output time, and the memory and disk estimates before increasing FPS. Optional faster WGC polling requests a shorter interval and may cost more without adding frames. A static image naturally produces repeats. Disconnected audio devices leave silence on their track while Silune retries the original input. An extra app can reconnect only if its file and login match unambiguously.

[Verification and limits](https://github.com/kyomi-ml/Silune/blob/master/docs/engineering/STUDIO-TESTS.md#candidate-101) · [Privacy](../PRIVACY.md)
