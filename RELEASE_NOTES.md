## Silune для Windows x64

[![Демонстрация Silune](https://raw.githubusercontent.com/kyomi-ml/Pupue/master/assets/screenshots/silune.gif)](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4)

[Скачать MSI](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.msi) · [Портативная версия ZIP](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.zip) · [Видео со звуком · 18 секунд · 1080p60](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4) · [English guide](https://github.com/kyomi-ml/Pupue/blob/master/README.en.md)

**Pupue 5.0.0** объединяет настройку устройства, профили, диагностику и обслуживание в одном окне. Откройте его левым щелчком по значку в трее или выполните `pupue.exe --silune`, чтобы настроить профиль без платы.

- **Восемь разделов и поиск.** Нажмите Ctrl+K, найдите нужный параметр и перейдите к нему. Черновик сохраняется при смене вкладки.
- **Профили.** Сравнивайте настройки перед импортом, отменяйте правки и возвращайтесь к предыдущим ревизиям.
- **Компактное окно.** В настройках можно закрепить мини-окно, выбрать масштаб и остановить фоновую волну. Размер и положение восстанавливаются после перезапуска.
- **Подключение.** В автономном редакторе проверьте плату и мышь без запуска рабочего сеанса. Для паузы выделена отдельная очередь. Ошибка подтверждения STOP остаётся видимой после потери связи.

### Установка и обновление

Для Windows x64 нужен Microsoft Edge WebView2 Runtime. Выберите MSI для установки или полностью распакуйте ZIP. Перед переходом с 4.x завершите Pupue через трей и сохраните копию `%LOCALAPPDATA%\Pupue`. Установка приложения не требует автоматической записи прошивки.

У EXE и MSI нет подписи издателя Authenticode. К выпуску прилагаются контрольные суммы, подписанный манифест поставки и перечень компонентов. В демонстрации используются тестовые данные. Изображения ULX и ZOWIE иллюстрируют интерфейс. Проверенная конфигурация платы и оставшиеся ограничения перечислены в отчёте.

[Инструкция и возврат к предыдущей версии](https://github.com/kyomi-ml/Pupue/blob/v5.0.0/docs/GUIDE.ru.md) · [Что проверено](https://github.com/kyomi-ml/Pupue/blob/v5.0.0/docs/engineering/QA-5.0.0.md) · [Поддержка](https://github.com/kyomi-ml/Pupue/issues/new/choose)
