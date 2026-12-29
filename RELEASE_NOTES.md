## Silune 0.8.3 · Studio Preview · Windows x64

[**Скачать Silune 0.8.3 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.3/Silune-0.8.3-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.3/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.3/docs/engineering/STUDIO-TESTS.md)

**Запишите игру, разговор и микрофон отдельно**

На главной нажмите **Выбрать источник**, укажите окно игры и включите **Звук → Только приложение**. В **Запись → Микшер → Программы и устройства** добавьте голосовой чат. При необходимости включите микрофон. В MP4 будет общий микс и отдельная дорожка каждого входа. Для просмотра достаточно микса.

- Нажмите на канал, чтобы изменить громкость, моно и задержку. Для микрофона выберите **Говорить при удержании**. Для прослушивания явно выберите наушники.
- Используйте до пяти источников и шести дорожек. Чтобы убрать чат из микса, оставьте его только на отдельной дорожке. Она всё ещё есть в файле. Удалите её перед отправкой, если разговор приватный.
- Запускайте запись, ставьте метки и сохраняйте повторы с нижней панели. Даже при переходе в настройки управление остаётся в главном окне.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.3, версия Windows Installer 8.0.3. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.3-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.3
```

### English

**Record the game, voice chat and microphone separately**

Select the game window on the home screen and choose **Application only**. In **Recording → Mixer → Apps and devices**, add your chat application. Enable the microphone if needed. The MP4 contains a full mix for playback and individual tracks for editing.

Adjust gain, mono, delay and mute by channel. Set **Push to talk** on a microphone and choose headphones explicitly before monitoring. Up to five inputs can feed six tracks. Leaving chat out of the mix still keeps it on its own track. Remove that track before sharing if the conversation is private.

Start recording, set markers and save instant replays from the bottom bar. The controls remain in the main window while you work on other pages.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.3 for product 0.8.3. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
