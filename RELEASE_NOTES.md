## Silune 1.0.2 · Windows x64

[**Скачать Silune 1.0.2**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.2/Silune-1.0.2-windows-x64.msi) · [Руководство](https://github.com/kyomi-ml/Silune/blob/v1.0.2/docs/STUDIO-1.0.2.md#ru) · [English guide](https://github.com/kyomi-ml/Silune/blob/v1.0.2/docs/STUDIO-1.0.2.md#en)

Теперь в главном меню три вкладки — **Запись**, **Клипы** и **Настройки**. Выберите окно игры или экран, проверьте звук и нажмите **Начать запись**. Пауза и остановка находятся рядом с таймером.

![Главное окно Silune](https://raw.githubusercontent.com/kyomi-ml/Silune/v1.0.2/media/studio-ru.png)

### Как сохранить последние 30 секунд

Откройте **Мгновенный повтор**, включите **Хранить последние кадры**, поставьте 30 секунд и нажмите **Применить**. Запустите буфер. После нужного момента нажмите **Сохранить повтор**. Для записи только клипов оставьте **Сохранять весь сеанс** выключенным.

- **Качество** предлагает готовые профили. Ручной выбор видеокарты, кодека и битрейта доступен в **Дополнительно**.
- **Клипы → Фильтры** позволяет показать только повторы или отсортировать записи по размеру.
- **Настройки** объединяют папки, горячие клавиши и правила автоматической записи. Оформление и звуки находятся в **Персонализации**.

### Обновление

Дождитесь сохранения видео, выйдите из Silune через трей и сохраните копию `%LOCALAPPDATA%\Pupue`. Установите MSI поверх текущей версии. Номер Windows Installer — 8.2.2. Прошивка и USB-идентификаторы не меняются.

Эфиры, сцены, микшер, виртуальная камера и удалённое управление убраны из интерфейса. Старые настройки сохранены. Установщик не регистрирует и не удаляет системную камеру. Экспериментальный компонент остаётся в пакете. На Windows Server ранее наблюдался отказ `IMFVirtualCamera::Start` с кодом `0x80070005`.

У MSI нет подписи издателя Authenticode. Доступны [проверка загрузки](https://github.com/kyomi-ml/Silune#verify) и [результаты аппаратных проверок 1.0.1](https://github.com/kyomi-ml/Silune/blob/v1.0.2/docs/engineering/STUDIO-GPU-101.md). Длительная игровая запись при 144 FPS и физический HDR-дисплей не проверялись.

**SHA-256 · MSI**

<!-- msi-sha256 -->

### English

Use **Recording** to start, pause or stop a recording and save instant replays. Find videos under **Clips** and configure shortcuts, folders and automatic recording under **Settings**. Advanced capture controls appear on request. The interface no longer includes streaming, scenes, studio mixer, virtual camera or remote controls. Previous settings stay on disk.

Exit Silune and back up your profile before upgrading. Windows Installer displays 8.2.2. This MSI has no Authenticode publisher signature. The experimental camera component remains embedded and is not registered during setup. Windows Server previously denied camera startup with `0x80070005`.
