## Silune 1.0.5 · Windows x64

[**Скачать Silune 1.0.5**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.5/Silune-1.0.5-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v1.0.5/docs/STUDIO-1.0.5.md#ru) · [English guide](https://github.com/kyomi-ml/Silune/blob/v1.0.5/docs/STUDIO-1.0.5.md#en)

### Последние две минуты в оперативной памяти

Запустите буфер один раз перед игрой. Когда счётчик дойдёт до **02:00**, новые кадры продолжат заменять старые. После каждого удачного момента можно сохранить отдельный клип.

1. В **Записи** выберите окно игры или экран. Откройте **Мгновенный повтор** и включите **Буфер в ОЗУ**.
2. Укажите **120 секунд**. Если нужны только клипы, оставьте **Также сохранять весь сеанс** выключенным.
3. Нажмите **Применить → Запустить буфер**. Используйте горячую клавишу из главного окна или нажмите **Сохранить повтор**. Дождитесь сообщения **Повтор сохранён**.

Silune хранит сжатое видео и звук в памяти и записывает клип и его метки на диск при сохранении. Запись всего сеанса на диск включается отдельно. При нехватке памяти доступная история может стать короче. Счётчик покажет, сколько видео осталось. При остановке буфера несохранённые кадры пропадут.

Старые настройки SSD автоматически переходят на ОЗУ. Сохраняются длительность, правила приложений и горячие клавиши. Чтобы ускорить сохранение, Silune сразу запрашивает ключевой кадр у кодировщика. Если запись файла занимает больше 0,75 секунды, при включённых уведомлениях над игрой появится тихая плашка **Сохранение…**. Звук прозвучит только после успеха, если он включён. При высокой нагрузке возможны пропуски кадров.

### Обновление

Остановите запись, дождитесь сохранения видео и выйдите из Silune через трей. Сохраните копию `%LOCALAPPDATA%\Pupue` и установите MSI поверх текущей версии. Windows Installer показывает номер **8.2.5**.

У MSI нет подписи издателя Authenticode. Перед запуском [проверьте загрузку](https://github.com/kyomi-ml/Silune#verify). Комплект не содержит образа прошивки или программы записи на плату. Экспериментальная камера скрыта, MSI не регистрирует и не удаляет её. На Windows Server запуск `IMFVirtualCamera::Start` ранее завершался ошибкой `0x80070005`.

Проверки записи на NVIDIA и AMD выполнялись на синтетическом видео. Длительная игровая запись при 144 FPS, физический HDR-дисплей и видеокарта Intel в этой версии не проверялись.

**SHA-256 · MSI**

<!-- msi-sha256 -->

### English

Instant replay now keeps compressed video and sound in RAM. Choose a window or display in **Recording**. Turn on **Instant replay → Replay in RAM**, choose **120 seconds** and leave **Also save the full session** off for clips only. Click **Apply**, then **Start buffer** once.

At **02:00** new frames keep replacing older ones. Use the shortcut shown in the main window or click **Save replay**. Silune requests an early keyframe, writes a separate clip and its metadata to disk and keeps the buffer running. For longer saves, a silent progress message can appear over the game. Wait for **Replay saved**. Low memory can shorten the available history. Stopping the buffer discards unsaved footage.

Your replay duration, game rules and shortcuts carry over. Old SSD settings automatically use RAM. Full-session recording still writes to disk. Recordings were tested with synthetic video on NVIDIA and AMD. Heavy loads can cause dropped frames. Sustained gameplay at 144 FPS, physical HDR displays and Intel GPUs remain untested in this version.

Stop recording, exit Silune and back up your profile before installing. Windows Installer reports **8.2.5**. This MSI has no Authenticode publisher signature. The package excludes the board image and programmer. Setup leaves the experimental camera registration unchanged. Windows Server previously denied camera startup with `0x80070005`.
