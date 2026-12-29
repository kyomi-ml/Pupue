## Silune 0.8.4 · Studio Preview · Windows x64

[**Скачать Silune 0.8.4 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.4/Silune-0.8.4-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.4/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.4/docs/engineering/STUDIO-TESTS.md)

**Запись, повторы и клипы в одном окне на Rust**

Интерфейс Silune работает через Direct2D и DirectWrite. Устанавливать WebView2 больше не нужно.

На главной нажмите **Выбрать источник**, укажите окно и проверьте границы кнопкой **Показать кадр**. Выберите звук, запишите видео и откройте результат в **Клипах**. Проигрыватель откроется в том же окне с выключенным звуком.

- В **Клипы → Добавить** вставьте путь к файлу или папке с MP4, MOV и M4V. Через **Сведения** дайте ролику имя, укажите игру, теги и альбомы. Оригиналы останутся на месте.
- Настройте лимит папки в МиБ. По умолчанию лимита нет. Старые незащищённые повторы можно убрать в корзину Silune, где их можно восстановить. Файлы занимают место до отдельного подтверждения удаления.
- В разделе **Запись** можно выбрать конкретную видеокарту. В **Silune Lab** проверьте её на тестовом видео. Если аппаратный кодировщик недоступен, попробуйте автоматический выбор или CPU.
- Запись открывается по умолчанию и не зависит от профиля дополнительного устройства. Настройки и видеоролики остаются на вашем компьютере.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.4, версия Windows Installer 8.0.4. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.4-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.4
```

### English

**Recording, instant replay and clips in one native Rust window**

Silune draws the interface with Direct2D and DirectWrite. You can run it without installing WebView2.

Choose a source on the overview, preview a frame to check the crop, then choose the sound and start recording. Find the result in **Clips**. The player opens muted in the same window.

- In **Clips → Add**, paste a local path to a file or folder containing MP4, MOV or M4V video. Edit titles, game names, tags and albums without moving the originals.
- Set a folder budget in MiB if you want to move older unprotected replays to Silune's trash. The default is unlimited. Restore a clip there or confirm permanent deletion separately. Items in the trash still use disk space.
- Choose a GPU in **Recording** and try the synthetic video test in **Silune Lab**. If the hardware encoder is unavailable, try automatic selection or choose CPU.
- Recording opens by default and stays available if the optional device profile is missing or damaged. Your videos and settings stay local.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.4 for product 0.8.4. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
