## Silune 0.8.6 · Studio Preview · Windows x64

[**Скачать Silune 0.8.6 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.6/Silune-0.8.6-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.6/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.6/docs/engineering/STUDIO-TESTS.md)

**Соберите короткое видео из нескольких клипов**

В разделе **Клипы** выберите запись и откройте **Монтаж**. Найдите нужный кадр стрелками ← и →, нажмите **Разделить** и уберите лишнее. Через **Добавить клип** можно продолжить ролик другой записью. Правки сохраняются на этом компьютере, исходные файлы остаются целыми.

- Выберите **Изменить**, чтобы обрезать фрагмент, изменить скорость, добавить стоп-кадр, переход или надпись. В разделе **Субтитры** можно задать текст и время его появления.
- Настройте громкость отдельных дорожек. Предпросмотр без звука. В готовый файл попадёт один микс.
- В разделе **Формат** выберите горизонтальное, вертикальное или квадратное видео. Нажмите **Экспорт MP4**. Готовая копия появится в папке записи и в «Клипах». Если аппаратный кодировщик недоступен, выберите CPU.

Исправлена обработка задержавшихся кадров. Теперь Silune различает паузу в работе приложения и тайм-аут ответа устройства. Новые отчёты помогают сравнить начало и конец длительного сеанса. Причина замедления на конкретном ПК пока не подтверждена.

**Установка и обновление**

Сохраните изменения и остановите запись. Завершите Silune через «STOP и выход» в трее. Перед обновлением сделайте личную копию папки профиля. Установите MSI и откройте **Silune** через меню «Пуск». В **Silune Lab → Проверить запись** доступен тест без захвата экрана и микрофона. Для записи не нужна плата. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. Номер продукта 0.8.6, версия Windows Installer 8.0.6. Подписи издателя Authenticode нет. Сверьте SHA-256 и происхождение MSI до запуска.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.6-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.6
```

### English

**Turn recordings into a short video**

In **Clips**, choose a recording and open **Video editor**. Step through frames with ← and →, split the clip and remove anything you don't need. Use **Add a clip** to bring in another recording. Edits are saved on this computer and your originals stay intact.

- Trim a segment, change its speed or add a freeze frame, transition or title. Enter your own captions and display times.
- Set the level of each audio track. The preview is silent. The exported video contains one mix.
- Choose landscape, portrait or square under **Format**, then export an MP4. Find the new copy in your recording folder and in **Clips**. Select CPU if a hardware encoder is unavailable.

Silune now discards stale positive frames and distinguishes a stalled application from a device reply timeout. New reports let you compare the beginning and end of long sessions. The cause of the reported slowdown on a particular PC is still unconfirmed.

Stop recording and exit Silune from the tray before upgrading. Keep a private profile backup. Open **Silune** from Start. Use **Silune Lab → Test recording** to try the encoder without screen or microphone access. Windows Installer uses build 8.0.6 for product 0.8.6. The MSI has no Authenticode publisher signature. Check its SHA-256 and GitHub build provenance before installation. No controller is required for recording.
