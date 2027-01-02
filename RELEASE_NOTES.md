## Silune 1.0.4 · Windows x64

[**Скачать Silune 1.0.4**](https://github.com/kyomi-ml/Silune/releases/download/v1.0.4/Silune-1.0.4-windows-x64.msi) · [Меню в трее](https://github.com/kyomi-ml/Silune/blob/v1.0.4/docs/STUDIO-1.0.4.md#tray-ru) · [English guide](https://github.com/kyomi-ml/Silune/blob/v1.0.4/docs/STUDIO-1.0.4.md#tray-en)

### Тёмное меню в трее Windows

Щёлкните правой кнопкой мыши по значку Silune рядом с часами. Теперь у меню стандартные строки Windows в тёмном оформлении. Мы убрали стеклянные плашки и декоративную стрелку у команды повтора. Все команды остались на своих местах.

- Верхняя строка показывает состояние Silune. Нажмите на неё, чтобы открыть главное окно.
- **Сохранить повтор** сохраняет клип прямо из трея. Команда появляется после первых кадров в буфере и скрывается на время сохранения.
- **Остановить и выйти** завершает работу приложения. Сначала сохраните нужный фрагмент из буфера.

Если включена высокая контрастность или тёмное меню недоступно, Windows использует системные цвета. В этом случае меню может быть светлым.

### Непрерывный буфер и уведомления

Для нового буфера Silune предлагает **120 секунд на SSD**. Ваши настройки длительности и хранилища сохраняются. Рядом с **Сохранить повтор** видна длина доступного клипа. Когда буфер заполнится, новые кадры продолжат заменять старые. Сохраняйте ещё один повтор после каждого удачного момента. На паузе Silune сохраняет клип до последнего готового фрагмента. Исправили повторные нажатия горячей клавиши. Отсчёт удержания начинается заново при каждом нажатии.

После успешного сохранения повтора или полной записи появится короткое [уведомление](https://github.com/kyomi-ml/Silune/blob/v1.0.4/docs/STUDIO-1.0.4.md#notice-ru). В игре оно видно в правом верхнем углу, если это позволяет полноэкранный режим. В **Настройки → Персонализация** можно отдельно выключить сообщения и звук. Начальная громкость сигнала — 10%. Если вы уже выбрали громкость, в том числе 0, Silune оставит её.

### Обновление

Остановите запись, дождитесь сохранения видео и выйдите из Silune через трей. Сохраните копию `%LOCALAPPDATA%\Pupue` и установите MSI поверх текущей версии. Windows Installer показывает номер **8.2.4**.

В Windows-версии нет образа прошивки и программы записи на плату. В диагностике можно проверить состав комплекта. Прошивка и USB-идентификаторы остаются без изменений.

Виртуальная камера остаётся экспериментальной и скрыта в интерфейсе. MSI не регистрирует и не удаляет её. На Windows Server запуск `IMFVirtualCamera::Start` ранее завершался ошибкой `0x80070005`.

У MSI нет подписи издателя Authenticode. Перед запуском [проверьте загрузку](https://github.com/kyomi-ml/Silune#verify). [Аппаратные проверки 1.0.1](https://github.com/kyomi-ml/Silune/blob/v1.0.4/docs/engineering/STUDIO-GPU-101.md) проводились на коротких синтетических записях. Длительная игровая запись при 144 FPS и физический HDR-дисплей не проверялись.

**SHA-256 · MSI**

<!-- msi-sha256 -->

### English

Right-click the Silune icon near the clock to open the dark Windows tray menu. Standard menu items replace the glass panels, and **Save replay** no longer has a decorative arrow. With high contrast enabled or dark menus unavailable, Windows uses the system colors.

All commands are still in place. Select the status line to open Silune. **Save replay** saves a clip directly from the tray once the buffer has footage and no save is in progress. Save any footage you want to keep before choosing **Stop and exit**.

New buffers default to **120 seconds on SSD**. Existing settings stay in place. The counter shows how much you can save. Once the buffer fills, you can keep saving highlights as new frames replace older ones.

After saving a replay or full recording, Silune shows a brief [notification](https://github.com/kyomi-ml/Silune/blob/v1.0.4/docs/STUDIO-1.0.4.md#notice-en). Exclusive fullscreen games may hide it. **Settings → Personalisation** lets you disable notifications and sound separately. The save sound defaults to 10% and respects existing settings, including mute.

Stop recording, exit Silune and back up your profile before installing. Windows Installer reports **8.2.4**. This MSI has no Authenticode publisher signature. The package excludes the board image and programmer. The experimental camera stays unregistered by setup. Windows Server previously denied camera startup with `0x80070005`. Sustained gameplay at 144 FPS and physical HDR displays remain untested.
