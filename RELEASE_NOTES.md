## Silune 1.0.0 · Windows x64

[**Скачать для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.0/Silune-1.0.0-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v1.0.0/docs/STUDIO.md) · [Проверки и ограничения](https://github.com/kyomi-ml/Silune/blob/v1.0.0/docs/engineering/STUDIO-TESTS.md)

**Сохраните последние секунды игры, соберите клип и выйдите в эфир из одного окна.**

1. В **Записи** выберите окно или экран и включите мгновенный повтор. Одной клавише можно назначить две длины клипа. Например, нажатие сохранит 15 секунд, а удержание 600 мс — до 90 секунд при буфере такой длины.
2. В **Микшере** разделите звук игры, голосового чата и микрофона. Для монтажа сохраните отдельные дорожки вместе с общим миксом.
3. В **Сценах** добавьте слои, настройте переход и проверьте кадр перед переключением. Можно импортировать поддерживаемые элементы коллекций OBS.
4. Откройте **Клипы → Сведения** и сохраните MP4 или MKV без перекодирования. В MKV остаются все звуковые дорожки, а метки становятся главами. Для обрезки, титров и экспорта нового MP4 откройте **Монтаж**.
5. В **Записи** запустите эфир. По умолчанию ключ не сохраняется. Для Twitch и YouTube можно включить сохранение ключа с защитой Windows DPAPI для текущего пользователя. Виртуальная камера 720p30 устанавливается отдельной кнопкой с подтверждением Windows. Звук выберите в приложении для звонка.

**Ограничение камеры.** Виртуальная камера в 1.0.0 экспериментальная. На Windows Server в GitHub Actions компонент установился и передал кадры напрямую через COM. При запуске системного видеосеанса Windows вернула «Доступ запрещён» (`IMFVirtualCamera::Start`, `0x80070005`). Передача видео в приложения для звонков пока не подтверждена.

**Кодеки и HDR.** Откройте **Запись → Качество** и выберите H.264, HEVC или AV1. Silune проверяет запись и воспроизведение HEVC и AV1 перед сохранением профиля. Обычные профили преобразуют HDR в SDR. Для **HEVC HDR** включите HDR в Windows, выберите одно окно или один дисплей через Windows Graphics Capture и отключите сцены, наложения, эфир и виртуальную камеру.

**Если работа прервалась.** Оставьте `.mp4.partial` в папке записи. Silune попробует автоматически восстановить целые фрагменты последней записи в отдельный MP4. Редактор хранит одно задание экспорта в локальной очереди SQLite и после сбоя может запустить его заново. Отменённое задание не повторится.

**Субтитры.** Укажите дорожку фрагмента длиной до трёх минут и нажмите **Распознать**. Нужен локальный распознаватель Windows SAPI. На тестовом ПК его не было, поэтому распознавание реальной записи не проверялось. Текст можно ввести вручную.

**Перед установкой** остановите запись и завершите Silune через меню в трее. Сохраните копию профиля. Установите один MSI и откройте Silune через «Пуск». Обычная установка выполняется для текущего пользователя. Плата для записи не нужна. Прошивка в комплект не входит. В **Silune Lab → Проверить запись** можно проверить кодировщик без доступа к экрану и микрофону.

**Совместимость.** Рекомендуется Windows 11 x64 с Media Foundation. Аппаратное кодирование H.264 проверено на встроенной AMD Radeon Graphics. На тестовой Radeon RX 580 кодировщик не запустился. В этом случае выберите другой адаптер или CPU. Для HEVC и HEVC HDR проверены синтетические ролики. Аппаратное кодирование AV1, физические видеокарты NVIDIA и Intel, захват с HDR-дисплея и частоты 240–540 Гц не проверялись. Для Twitch и YouTube есть профили. RTMP, RTMPS и SRT проверены только на локальных серверах. Облачной ленты и публикации клипов по ссылке в этой версии нет.

**Проверка загрузки.** Версия Silune 1.0.0 соответствует номеру пакета Windows Installer 8.2.0. У MSI нет подписи издателя Authenticode. Сверьте SHA-256 и происхождение сборки GitHub.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-1.0.0-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v1.0.0
```

### English

**Save a replay, cut a clip and go live in one window.**

- In **Recording**, select a window or display, set your replay length and choose a press or hold shortcut. Use **Mixer** to keep a mix and separate game, chat and microphone tracks.
- In **Scenes**, arrange sources, import supported OBS collection items and check a transition before putting it on air.
- In **Clips → Details**, save an MP4 or MKV without re-encoding. MKV preserves all audio tracks and turns markers into chapters. Open **Video editor** to trim, title and export a new MP4 while keeping the originals.
- In **Recording**, start a broadcast. Saving keys is off by default. Twitch and YouTube presets offer optional per-user storage with Windows DPAPI. The 720p30 virtual camera installs separately with a Windows elevation prompt. Choose audio in the calling application.

**Camera limitation.** The virtual camera is experimental in 1.0.0. Installation and direct COM frame delivery passed on Windows Server in GitHub Actions. Windows denied the system session at `IMFVirtualCamera::Start` (`0x80070005`). Video delivery to calling apps remains unverified.

**Codecs and HDR.** Choose H.264, HEVC or AV1 under **Recording → Quality**. Silune tests HEVC and AV1 encoding and playback before saving the profile. Standard profiles convert HDR input to SDR. For **HEVC HDR**, enable Windows HDR, select a single window or display with Windows Graphics Capture and turn off scenes, overlays, streaming and the virtual camera.

**Recovery.** Leave a `.mp4.partial` file in the recording folder after a crash. Silune automatically tries to recover complete fragments of the last recording to a separate MP4. The editor keeps one job in a local SQLite queue and can restart an interrupted export. Canceling removes the job.

**Subtitles.** Choose a track on a segment of up to three minutes and select **Transcribe**. You need a local Windows SAPI speech recognizer. The test PC lacked one, so transcription of an actual recording remains untested. You can also type captions manually.

Stop recording, exit Silune from the tray and back up your profile before upgrading. Run the per-user MSI, open Silune from Start and try **Silune Lab → Test recording** without capturing your screen or microphone. Recording does not require a controller.

Recommended system is Windows 11 x64 with Media Foundation. The integrated AMD Radeon Graphics encoder passed H.264 tests. The tested RX 580 encoder failed to start. Choose another adapter or CPU in that case. HEVC and HEVC HDR tests used synthetic video. Hardware AV1 encoding, physical NVIDIA and Intel adapters, HDR display capture and 240–540 Hz displays remain untested. Twitch and YouTube presets are included. RTMP, RTMPS and SRT were tested only against local servers. Accounts, cloud sharing and social feeds are outside this release.

Silune 1.0.0 uses Windows Installer version 8.2.0. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation.
