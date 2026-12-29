## Silune 0.8.1 · Studio Preview · Windows x64

[**Скачать Silune 0.8.1 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.1/Silune-0.8.1-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.1/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.1/docs/engineering/STUDIO-TESTS.md)

**Запись области и снимки**

Откройте **Silune → Запись**. Запись, настройки и Lab теперь находятся в одном окне. Выберите окно или дисплей. Откройте **Область захвата** и задайте границы в пикселях. Кнопка с камерой сохранит выбранную часть в PNG без микрофона и системного звука.

- Поставьте запись на паузу, чтобы сменить окно в одном файле. Если пишете звук приложения, можно выбрать другое окно того же процесса.
- Меню **Качество** позволяет настроить разрешение, FPS, битрейт и кодировщик. Видимость курсора настраивается рядом.
- Откройте **Горячие клавиши** и выберите Ctrl + Alt или Ctrl + Shift. Добавьте F8 для старта или остановки, F9 для паузы и F10 для снимка. По умолчанию сочетания выключены.
- Добавлена запись нескольких дисплеев и режим DXGI для одного экрана. Они пока требуют проверки на дополнительных конфигурациях. Для управления видимостью курсора используйте стандартную запись окна или дисплея.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.1, версия Windows Installer 8.0.1. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.1-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.1
```

### English

Open **Silune → Recording**. Recording, settings and Lab now share one window. Choose **Capture region** after selecting a window or display. Use the camera button to save a cropped PNG. Pause to switch windows within a recording. With application audio, stay in the same process. Customize bitrate, dimensions and FPS under **Quality**. Enable optional keys in **Shortcuts** and use your selected modifiers with F8 to record, F9 to pause or F10 for a screenshot. Multi-display and DXGI capture still need broader hardware testing.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.1 for product 0.8.1. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
