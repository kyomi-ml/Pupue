## Silune 0.8.0 · Studio Preview · Windows x64

[**Скачать Silune 0.8.0 для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.0/Silune-0.8.0-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v0.8.0/docs/STUDIO.md) · [Проверки](https://github.com/kyomi-ml/Silune/blob/v0.8.0/docs/engineering/STUDIO-TESTS.md)

Откройте **Silune Studio** в меню «Пуск». Выберите окно или дисплей, настройте звук и нажмите **Начать запись**. Видео H.264 сохраняется на компьютере в папке «Видео / Silune». Для пробы нажмите **Lab**. Он создаст тестовый MP4 без съёмки экрана, доступа к микрофону и звука в колонках.

- При нескольких источниках первая дорожка содержит общий микс. Остальные можно редактировать по отдельности. Микрофон и звук изначально выключены.
- Выбор «Только приложение» доступен для окна. В режиме «Приложение + остальное» фоновый звук включает и другие программы. Для аудио приложения требуется Windows от сборки 20348.
- Доступны аппаратное H.264, запасной профиль 720p30 на CPU, пауза и возобновление записи. Закрытие окна-источника заканчивает запись.
- Для записи не нужна плата. Прежние профили и Silune Lab сохранены. Прошивка и средство перепрошивки в установщик не входят.

Рекомендуется Windows 11 x64 с Media Foundation. На этом этапе Studio работает с SDR. Повторы, монтаж и эфиры появятся в следующих выпусках.

**Обновление с 7.1.0**. Сохраните изменения, закройте Silune через «STOP и выход» и сделайте резервную копию пользовательских данных. Номер продукта теперь 0.8.0, номер установщика Windows 8.0.0. Благодаря этому Windows распознаёт обновление.

**Проверка загрузки**. Подпись Authenticode отсутствует. Сверьте SHA-256 и происхождение MSI перед установкой.

<!-- msi-sha256 -->

```powershell
gh attestation verify .\Silune-0.8.0-windows-x64.msi --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.0
```

### English

Open **Silune Studio** from Start to record a window or display to MP4. Audio and the microphone start off. With multiple sources, track one is the playback mix and the remaining tracks are individual inputs. Try **Lab** for a silent test with generated media. Studio works offline without a board. This preview uses Windows build number 8.0.0 for upgrades from 7.1.0. The installer has no Authenticode signature. Check its hash and GitHub attestation above.
