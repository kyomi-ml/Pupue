## Silune 1.0.3 · Windows x64

[**Скачать Silune 1.0.3**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.3/Silune-1.0.3-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v1.0.3/docs/STUDIO-1.0.3.md#ru) · [English guide](https://github.com/kyomi-ml/Silune/blob/v1.0.3/docs/STUDIO-1.0.3.md#en)

### Просмотр и порядок в библиотеке

Откройте **Клипы** и нажмите на миниатюру. Видео начнёт воспроизводиться без звука. Кнопка **Включить звук** находится под видео. Для роликов с чёрным первым кадром Silune ищет более информативный кадр в начале записи.

![Библиотека клипов Silune](https://raw.githubusercontent.com/kyomi-ml/Silune/v1.0.3/media/clips-ru.png)

- **Убрать из библиотеки** на карточке отправляет клип в корзину Silune. Файл остаётся на диске. Вернуть клип можно через **Клипы → Корзина → Восстановить**.
- Карточки, кнопки и панели получили единое оформление.
- Для пользователей платы результат проверки подключения виден сразу. [Проверку пикселя](https://github.com/kyomi-ml/Silune/blob/v1.0.3/docs/STUDIO-1.0.3.md#board-ru) можно открыть прямо из раздела **Триггер**.

### Обновление

Остановите запись, дождитесь сохранения видео и выйдите из Silune через трей. Сохраните копию `%LOCALAPPDATA%\Pupue` и установите MSI поверх текущей версии. Windows Installer показывает номер **8.2.3**.

В Windows-версии нет образа прошивки и программы записи на плату. В диагностике можно проверить состав комплекта. Прошивка и USB-идентификаторы остаются без изменений.

Виртуальная камера остаётся экспериментальной и скрыта в интерфейсе. MSI не регистрирует и не удаляет её. На Windows Server запуск `IMFVirtualCamera::Start` ранее завершался ошибкой `0x80070005`.

У MSI нет подписи издателя Authenticode. Перед запуском [проверьте загрузку](https://github.com/kyomi-ml/Silune#verify). [Аппаратные проверки 1.0.1](https://github.com/kyomi-ml/Silune/blob/v1.0.3/docs/engineering/STUDIO-GPU-101.md) проводились на коротких синтетических записях. Длительная игровая запись при 144 FPS и физический HDR-дисплей не проверялись.

**SHA-256 · MSI**

<!-- msi-sha256 -->

### English

Open **Clips** and select a thumbnail. Playback starts muted. Click **Unmute** to listen. When a video starts on black, Silune looks for a later frame to use as its thumbnail. The controls and cards now share a consistent layout.

Choose **Remove from library** on any clip card to keep the original file on disk. To undo, go to **Clips → Trash → Restore**. The optional **Trigger** section now links directly to the [pixel test](https://github.com/kyomi-ml/Silune/blob/v1.0.3/docs/STUDIO-1.0.3.md#board-en) and shows connection check results immediately.

Stop recording, exit Silune and back up your profile before installing. Windows Installer reports **8.2.3**. This MSI has no Authenticode publisher signature. The package excludes the board image and programmer. The experimental camera stays unregistered by setup. Windows Server previously denied camera startup with `0x80070005`. Sustained gameplay at 144 FPS and physical HDR displays remain untested.
