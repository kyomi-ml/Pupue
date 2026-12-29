## Silune 0.8.2 · Studio Preview · Windows x64

[**Скачать Silune 0.8.2 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.2/Silune-0.8.2-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.2/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.2/docs/engineering/STUDIO-TESTS.md)

**Сохраняйте последние секунды игры**

Откройте **Запись → Мгновенный повтор** в главном меню. Включите **Хранить последние кадры**, выберите длительность от 15 секунд до 20 минут и нажмите **Применить**. Выберите источник и нужный звук. Запустите буфер и нажмите **Сохранить клип**, когда произойдёт что-то интересное.

- Включите **Сохранять весь сеанс**, если хотите получить полную запись вместе с клипами. В каждом файле сохраняются все звуковые дорожки.
- В **Запись → Горячие клавиши** нажмите **Добавить сочетание**. Выберите действие, клавишу и способ срабатывания. По умолчанию сочетания выключены.
- Назначьте на одну клавишу два клипа. Например, короткое нажатие сохранит 15 секунд, удержание 600 мс сохранит весь буфер. Порог и длительность клипа настраиваются отдельно. Для записи доступно **Пока держу**.
- Клип начинается с ближайшего предыдущего ключевого кадра. Под таймером видны фактические границы. Пока буфер наполняется, сохраняется доступная часть.
- В RAM под сжатые данные выделяется до 96 МиБ. Для длинных клипов выберите SSD. Остановка очищает несохранённый буфер.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.2, версия Windows Installer 8.0.2. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.2-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.2
```

### English

**Save the last moments of a game**

Open **Recording → Instant replay**. Enable **Keep recent footage**, choose 15 seconds to 20 minutes and select **Apply**. Pick a source, set your audio and start buffering. Select **Save clip** under the timer to keep recent footage. Enable **Save full session** to record at the same time.

In **Recording → Shortcuts**, choose **Add shortcut**. Bind a short press to a 15-second clip and a 600 ms hold of the same keys to the entire buffer. Set the delay and clip duration independently, or choose **While held** to stop recording when you release. Shortcuts stay off until you enable them.

Clips start at the preceding keyframe and preserve all audio tracks. The 96 MiB compressed RAM buffer suits short clips. Choose SSD for longer history. Stopping clears unsaved history.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.2 for product 0.8.2. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
