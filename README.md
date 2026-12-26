<p align="center"><img src="assets/silune/mark.svg" width="72" alt=""></p>
<h1 align="center">Silune <sup>5.0.0</sup></h1>
<p align="center"><strong>Окно управления Pupue для Windows</strong><br>Настройте профиль, проверьте мышь и посмотрите состояние Arduino Leonardo.</p>
<p align="center">
  <a href="https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.msi"><img alt="Установить для Windows x64" src="https://img.shields.io/badge/Windows_x64-Скачать_MSI-e9eaec?style=for-the-badge&amp;labelColor=25272b"></a>
  <a href="https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.zip"><img alt="Загрузить ZIP" src="https://img.shields.io/badge/Portable-ZIP-383a40?style=for-the-badge&amp;labelColor=25272b"></a>
</p>
<p align="center"><a href="README.en.md">English</a> · <a href="docs/GUIDE.ru.md">Руководство</a> · <a href="https://github.com/kyomi-ml/Pupue/releases/tag/v5.0.0">Файлы и контрольные суммы</a> · <a href="CHANGELOG.md">История</a></p>

[![Обзор, настройка зоны захвата, профили и параметры окна](assets/screenshots/silune.gif)](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4)

<p align="center"><a href="https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/silune.mp4">Смотреть видео · 16 секунд · MP4</a> · <a href="assets/screenshots/overview.png">Открыть статичный кадр</a></p>

**Pupue** работает в трее Windows. Приложение анализирует выбранную область экрана, а плата Leonardo обрабатывает сигналы мыши и управляет устройством. Через **Silune** можно редактировать профиль даже без подключённой платы. Учётная запись не нужна.

На видео показан интерфейс с демонстрационными данными. Finalmouse ULX и ZOWIE XL2586X служат иллюстрациями. Приложение получает частоту дисплея от Windows. Базовая аппаратная конфигурация проекта — SteelSeries Rival 3, Arduino Leonardo и USB Host Shield 2.0.

## С чего начать

| Задача | Что понадобится |
| --- | --- |
| Посмотреть интерфейс и настроить профиль | Windows x64, Microsoft Edge WebView2 Runtime и [архив ZIP](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.zip). Распакуйте его и выполните `.\pupue.exe --silune` |
| Пользоваться приложением из трея | [Установщик MSI](https://github.com/kyomi-ml/Pupue/releases/download/v5.0.0/pupue-5.0.0-windows-x64.msi), совместимая плата и мышь. Откройте Pupue из меню «Пуск» |
| Проверить плату без запуска рабочего сеанса | Откройте автономный редактор и выберите **Подключение → Проверить подключение** |
| Обновить версию 4.x | Завершите Pupue через трей. Сохраните копию `%LOCALAPPDATA%\Pupue` и установщик предыдущей версии. [Порядок обновления и возврата](docs/GUIDE.ru.md#обновление-и-возврат) |

**Перед установкой** скачайте рядом с MSI или ZIP одноимённый файл `.sha256` из [выпуска](https://github.com/kyomi-ml/Pupue/releases/tag/v5.0.0). У файлов Windows нет подписи издателя Authenticode. Контрольная сумма позволяет проверить целостность скачанного файла.

```powershell
$file = ".\pupue-5.0.0-windows-x64.msi"
$expected = ((Get-Content -Raw -LiteralPath "$file.sha256").Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) {
    throw "Сумма не совпала. Отмените установку и скачайте файл заново."
}
```

## Первые пять минут

1. **Откройте Silune** левым щелчком по значку Pupue в трее. Правый щелчок открывает меню быстрых действий. Если значок скрыт, раскройте область уведомлений.
2. **Проверьте «Обзор».** В рабочем сеансе здесь отображаются подключение, версия прошивки, протокол и размер области. В автономном режиме неподтверждённые значения оставлены пустыми.
3. **Сохраните исходные настройки** в «Профилях». Подберите параметры в черновике, переключайтесь между разделами, затем нажмите «Применить». При конфликте с файлом на диске выберите, какие изменения оставить.
4. **Настройте окно.** Стартовый размер составляет 888 × 576 при 100%. В разделе «Настройки» есть три масштаба, уменьшение движения и прозрачности, остановка фоновой волны и компактный режим 385 × 240.
5. **Завершите сеанс** через «STOP и выход» в трее. Красная кнопка рабочего окна скрывает редактор. В автономном режиме она закрывает приложение и предупреждает о черновике.

| Клавиши | Действие в редакторе |
| --- | --- |
| `Ctrl+K` | Найти настройку и перейти к ней |
| `Ctrl+S` | Применить изменения |
| `Ctrl+Z` / `Ctrl+Y` | Отменить или повторить правку |
| `←` / `→` | Переключить вкладку с клавиатуры, когда фокус внутри группы |
| `Esc` | Закрыть диалог или поиск |

## Восемь разделов

| Раздел | Для чего он нужен |
| --- | --- |
| Обзор | Проверить подключение и перейти к основным функциям |
| Триггер | Выбрать дисплей, задать размер и положение зоны, проверить цвет и тайминги |
| Наведение и Отдача | Проверить параметры двух независимых функций. Для работы требуется поддержка прошивки v8 |
| Профили | Создать именованный набор, посмотреть изменения перед импортом, вернуться к сохранённой версии |
| Диагностика | Сопоставить результаты сеансов и просмотреть содержимое пакета поддержки |
| Прошивка | Проверить состояние устройства и пройти мастер с отдельным подтверждением записи |
| Настройки | Управлять окном, звуками, автозапуском и проверкой обновлений |

[![Настройки монитора и зоны захвата в Silune](assets/screenshots/capture.png)](docs/GUIDE.ru.md)

**540 Гц и 75 FPS отвечают за разные вещи.** Первое значение относится к частоте обновления монитора на демонстрационном кадре. Второе задаёт частоту захвата области приложением. Настройки монитора в Windows остаются без изменений.

## Если что-то пошло не так

Перед запуском отдельной команды завершите второй экземпляр Pupue. В PowerShell перейдите в каталог с `pupue.exe`.

```powershell
.\pupue.exe --selftest --deep
.\pupue.exe --doctor
.\pupue.exe --board-status
```

Первые две команды помогают проверить локальное состояние. Последняя отдельно запрашивает состояние платы. Если WebView2 не запускается, откройте классический редактор командой `.\pupue.exe --control-center`. При сообщении «STOP не подтверждён» оставьте сеанс на паузе, проверьте USB и дождитесь подтверждения состояния платы. [Разбор ошибок](SUPPORT.md) · [Команды CLI](docs/CLI.ru.md)

## Сборка из исходников

Понадобятся Windows x64, Rust stable для MSVC, Visual Studio Build Tools с C++ и Windows SDK. Для изменения Silune нужен Node.js с npm. Для сборки прошивки используется PlatformIO. Все команды выполняются из корня репозитория.

```powershell
npm ci --prefix frontend
npm run build --prefix frontend
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --silune
```

## Документация

- [Руководство пользователя](docs/GUIDE.ru.md) · [CLI](docs/CLI.ru.md) · [Поддержка](SUPPORT.md) · [Конфиденциальность](PRIVACY.md)
- [Отчёт по версии 5.0.0](docs/engineering/QA-5.0.0.md) · [Производительность](PERFORMANCE.md) · [Архитектура](docs/engineering/ARCHITECTURE.md)
- [Сборка интерфейса и тест мыши](frontend/README.md) · [MSI](packaging/msi/README.md) · [Подготовка выпуска](RELEASING.md) · [Вклад в проект](CONTRIBUTING.md)
- [Сообщить об ошибке](https://github.com/kyomi-ml/Pupue/issues/new/choose) · [Приватное сообщение об уязвимости](SECURITY.md)

## Лицензии

Pupue 5.0.0 распространяется по [GPL-3.0-or-later](LICENSE). Условия исходного кода Pupue и порта Unibot приведены в [MIT](LICENSE-MIT-PUPUE.txt) и [NOTICE-UNIBOT](NOTICE-UNIBOT.md). См. также [сторонние компоненты](THIRD_PARTY_NOTICES.md) и [лицензии интерфейса](frontend/LICENSES.txt). Локальная копия доступна через `pupue.exe --licenses`.
