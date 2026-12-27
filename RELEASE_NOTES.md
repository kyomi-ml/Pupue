## Silune 6.0.0 · Windows x64

Проверьте кнопки мыши, сравните два теста ввода и настройте профиль в одном окне. **Silune Lab и редактор работают без платы и регистрации.** Для рабочего сеанса с контроллером нужна совместимая плата Arduino Leonardo.

**[Скачать установщик MSI](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.msi)** · [Скачать ZIP](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.zip) · [English guide](https://github.com/kyomi-ml/Silune/blob/v6.0.0/README.en.md)

[![Демонстрация Silune 6.0.0](https://raw.githubusercontent.com/kyomi-ml/Silune/v6.0.0/media/silune-6.gif)](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4)

[Видео со звуком · 48 с · 1080p60 · стерео](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4) · [Обзор](https://raw.githubusercontent.com/kyomi-ml/Silune/v6.0.0/media/overview-6.png) · [Silune Lab](https://raw.githubusercontent.com/kyomi-ml/Silune/v6.0.0/media/lab-6.png) · [Экран](https://raw.githubusercontent.com/kyomi-ml/Silune/v6.0.0/media/capture-6.png) · [Настройки](https://raw.githubusercontent.com/kyomi-ml/Silune/v6.0.0/media/settings-6.png)

### Что попробовать

- **Silune Lab.** Откройте «Мышь», выберите 15 секунд и нажмите «Начать». Двигайте мышь внутри поля, нажимайте кнопки и прокручивайте колесо. Сравните результаты в «Отчётах» или сохраните сводку в PDF, PNG, CSV или JSON. Lab измеряет события, которые получает окно. Частота опроса USB требует отдельного измерения.
- **Экран.** Проверьте однотонные заливки, градиент и движение полосы. Выйдите из развёрнутого режима по `Esc`.
- **Профили.** Добавьте заметки и теги. Перед импортом посмотрите различия и перенесите в черновик только нужные поля. После перезапуска можно восстановить совместимые правки.
- **Настройки.** Выберите один из десяти языков, включите звуки и попробуйте компактные окна Nano, Mini и Compact. В «Диагностике» доступна трёхсекундная проверка плавности интерфейса.

В карточках мыши и дисплея остались статичные иллюстрации. В ролике и на скриншотах показаны демонстрационные данные.

### Установка

Для редактора нужен Microsoft Edge WebView2 Runtime. Варианты поставки используют один и тот же профиль Windows.

| Файл | Как запустить | Проверка |
| --- | --- | --- |
| [MSI](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.msi) | Установите приложение и выберите **Silune** в меню «Пуск» | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.msi.sha256) |
| [ZIP](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.zip) | Распакуйте весь архив в отдельную папку и откройте `Silune.exe` | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune-6.0.0-windows-x64.zip.sha256) |
| [Silune.exe](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune.exe) | Запустите один файл. Для автономного редактора выполните `.\Silune.exe --silune` в PowerShell | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/Silune.exe.sha256) |

У файлов Windows нет подписи издателя Authenticode. Сверьте SHA-256 до запуска. [Инструкция по проверке загрузки и происхождения сборки](https://github.com/kyomi-ml/Silune/blob/v6.0.0/README.md#verify)

### Если у вас установлена Pupue

Сохраните изменения, завершите сеанс через «STOP и выход» и сделайте приватную копию `%LOCALAPPDATA%\Pupue`. Сохраните прежний установщик на случай отката. Запустите новый MSI поверх прежней MSI-версии. **Оставьте папку профиля на месте.** В меню «Пуск» теперь будет Silune, исполняемый файл называется `Silune.exe`. Обновление приложения не меняет прошивку платы.

[Первые шаги](https://github.com/kyomi-ml/Silune/blob/v6.0.0/docs/SILUNE-6.md#ru) · [Устройства](https://github.com/kyomi-ml/Silune/blob/v6.0.0/docs/DEVICES.md) · [Обновление и возврат](https://github.com/kyomi-ml/Silune/blob/v6.0.0/README.md#обновление-и-возврат) · [Поддержка](https://github.com/kyomi-ml/Silune/blob/v6.0.0/SUPPORT.md) · [Сообщить об ошибке](https://github.com/kyomi-ml/Silune/issues/new/choose)
