## Silune 6.0.0 для Windows x64 · предварительная версия

[![Демонстрация Silune 6](https://raw.githubusercontent.com/kyomi-ml/Silune/master/media/silune-6.gif)](https://github.com/kyomi-ml/Silune/blob/master/media/silune-6.mp4)

[Фильм со звуком · 48 секунд · 1080p60](https://github.com/kyomi-ml/Silune/blob/master/media/silune-6.mp4) · [Руководство](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-6.md#ru) · [English guide](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-6.md#en)

Приложение теперь называется **Silune**. Это имя появилось в меню «Пуск», трее и списке установленных программ. В составе сборки 6.0.0 исполняемый файл называется `Silune.exe`. Профиль остался по прежнему пути. Если вам нужен стабильный выпуск, откройте [страницу 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) или [заметки к нему](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASE_NOTES.md).

### Что попробовать

- В **Silune Lab** проверьте кнопки мыши и прокрутку, посмотрите траекторию движения или запустите тест экрана. Два сохранённых теста можно сравнить и экспортировать сводку в JSON, CSV, PNG или PDF. Отчёт отражает события, которые получил редактор.
- В **Настройках** выберите язык, включите звуки и попробуйте виджеты Nano, Mini и Compact.
- В **Профилях** пометьте наборы тегами, добавьте заметки и выберите поля для переноса в черновик. При следующем запуске редактор предложит восстановить несохранённые изменения.
- В **Диагностике** запустите трёхсекундный замер кадров, загрузки процессора и памяти. Проверка обновлений доступна по запросу в настройках.

### Установка и обновление

Для редактора нужен Microsoft Edge WebView2 Runtime. Завершите активный сеанс через «STOP и выход». Сохраните прежний установщик и приватную копию `%LOCALAPPDATA%\Pupue`. После обновления оставьте исходную папку профиля на месте.

| Файл | Назначение |
| --- | --- |
| `Silune-6.0.0-windows-x64.msi` | Установка для текущего пользователя Windows. Запускайте Silune через меню «Пуск». |
| `Silune-6.0.0-windows-x64.zip` | Распакуйте весь архив в отдельную папку. Для автономного редактора выполните `.\Silune.exe --silune` в этой папке. |
| `silune-6.mp4` | Видеопревью с демонстрационными данными. |

У локальной сборки для проверки нет подписи издателя Authenticode. Сверьте хеши EXE, MSI и ZIP с `SHA256SUMS.txt` из той же сборки. Обновление приложения не перепрошивает плату.

[Проверенные устройства](https://github.com/kyomi-ml/Silune/blob/master/docs/DEVICES.md) · [Сообщить об ошибке](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Конфиденциальность](https://github.com/kyomi-ml/Silune/blob/master/PRIVACY.md)
