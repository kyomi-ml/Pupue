## Silune 0.8.5 · Studio Preview · Windows x64

[**Скачать Silune 0.8.5 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.5/Silune-0.8.5-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.5/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.5/docs/engineering/STUDIO-TESTS.md)

**Запись по правилам и быстрые клипы**

Откройте **Запись**, выберите окно приложения и настройте качество. В разделе **Правила приложений** нажмите **Создать по выбранному окну**. Задайте задержку и включите **Автозапись**. Для звука приложения нужен отдельный переключатель. Микрофон, камера и клавиши в такую запись не попадают.

- Пока Silune запущена, правило срабатывает на активное окно выбранной программы. Остановите запись вручную, чтобы приостановить правило для этого запуска приложения. Включить его снова можно в списке правил.
- Включите **Мгновенный повтор** и в разделе **Моменты и клипы** разрешите сохранение клипа по метке. Близкие события в течение трёх секунд дают один запрос на клип.
- На время ручной записи можно добавить камеру и индикатор стрелок и кнопок мыши через **Слои записи**. Таймер остаётся виден при переходе между вкладками.
- Локальная голосовая команда требует установленного распознавания речи и отдельного разрешения на микрофон. Для событий CS2 есть экспериментальная интеграция. [Как настроить и отключить](https://github.com/kyomi-ml/Silune/blob/v0.8.5/docs/STUDIO.md).

Камера, распознавание речи и события реального матча требуют проверки на совместимом оборудовании. Обычная запись и ручные клипы работают независимо от этих дополнений.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.5, версия Windows Installer 8.0.5. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.5-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.5
```

### English

**App rules and quick highlights**

Choose an application window and quality in **Recording**. Open **App rules → Use selected window**. Choose a delay and enable **Auto-record**. App audio is a separate choice. Rules leave the microphone, camera and key overlay off.

- With Silune running, bring a matching window to the foreground. Stop manually to suppress the rule for that process until you rearm it or restart the app.
- Enable **Instant replay**, then choose **Save a clip when I add a marker** in **Highlights and clips**. Events within three seconds trigger a single clip request.
- In **Recording overlays**, add a camera or a directional key and mouse indicator to the next manual capture. The timer remains visible as you switch tabs.
- Voice commands require local Windows speech support and separate microphone permission. Experimental CS2 events are opt-in. See the [setup and removal guide](https://github.com/kyomi-ml/Silune/blob/v0.8.5/docs/STUDIO.md).

Physical camera input, spoken commands and live match events still need verification on a compatible system. Normal recording and manual clips work independently.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.5 for product 0.8.5. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
