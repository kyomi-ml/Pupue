<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Запись экрана, мгновенные повторы и отдельные дорожки звука</strong></p>

<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v0.8.3/Silune-0.8.3-windows-x64.msi"><strong>Скачать MSI 0.8.3 · Windows x64</strong></a>　·　<a href="README.en.md">English</a></p>

<p align="center"><a href="#первый-запуск">Быстрый старт</a>　·　<a href="docs/STUDIO.md#ru">Руководство</a>　·　<a href="https://kyomi-ml.github.io/Silune/ru/">Сайт</a>　·　<a href="CHANGELOG.md">История версий</a></p>

**Silune** сохраняет игру или окно приложения в MP4 на вашем компьютере. Оставьте весь сеанс или нажмите горячую клавишу и сохраните последние секунды. В одном окне можно выбрать источник, проверить кадр, разделить звук и сразу пересмотреть клип.

<p align="center"><a href="docs/STUDIO.md#ru"><img src="media/studio-ru.png" width="832" alt="Обзор Silune с источником, таймером, последними клипами и звуком"></a></p>

**Studio Preview** · Предварительные версии для Windows x64. На снимках показана компоновка 0.8.4 с демонстрационными данными. Проверенный установщик ниже может относиться к предыдущей версии. Для локальной записи не нужны сеть и аккаунт.

[План Silune 1.0.0](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md) · [Архив и версии установщиков](https://github.com/kyomi-ml/Silune/blob/master/docs/RELEASE-ARCHIVE.md)

<!-- downloads -->
## Скачать MSI 0.8.3

[**Скачайте MSI для Windows x64**](https://github.com/kyomi-ml/Silune/releases/download/v0.8.3/Silune-0.8.3-windows-x64.msi) для установки или обновления Silune. После установки откройте Silune через меню «Пуск». Для редактора нужен Microsoft Edge WebView2 Runtime.

**Обновляетесь с Pupue?** Сохраните изменения и завершите сеанс через «STOP и выход» в трее. Сделайте приватную копию `%LOCALAPPDATA%\Pupue` и сохраните старый установщик. [Как обновиться и вернуться к прежней версии](#обновление-и-возврат)

<a id="verify"></a>
<details>
<summary>Как проверить загрузку перед запуском</summary>

У MSI нет подписи издателя Authenticode. Откройте PowerShell в папке загрузки и проверьте файл перед запуском.

```powershell
$file = ".\Silune-0.8.3-windows-x64.msi"
$expected = '1d6b32ca394017a34c093ca87117827658de95eefdf5a65c5049ec74b946396b'
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Сумма не совпала. Не запускайте файл." }
"SHA-256 совпадает"
```

Проверьте происхождение сборки через GitHub CLI командой `gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml --source-ref refs/tags/v0.8.3`. В [репозитории](https://github.com/kyomi-ml/Silune/tree/master/docs/releases/v0.8.3) сохранены подписанный манифест сборки, список зависимостей и контрольная сумма MSI.

</details>
<!-- /downloads -->

## Первый запуск

1. Откройте **Silune** из меню «Пуск». В **Silune Lab → Проверить запись** создайте шестисекундный ролик без захвата рабочего стола и микрофона. В файле есть тестовые звуки. При создании они не воспроизводятся.
2. Нажмите **Выбрать источник**. Для видео одной программы выберите её окно. Для записи рабочего стола выберите дисплей и проверьте, что в кадре нет личных уведомлений.
3. Откройте **Запись → Качество** и выберите профиль. Начните с 1080p60 на GPU. При проблемах попробуйте другой адаптер или явный режим 720p30 на CPU.
4. Включите только нужный звук. Нажмите **Начать запись**. После остановки дождитесь готового MP4. С 0.8.4 он появится в **Клипах**.

## Сохраните нужный момент

| Задача | Что выбрать |
| --- | --- |
| Записать игру и голосовой чат отдельно | В **Запись → Микшер** выберите звук приложения, добавьте голосовой чат и при желании микрофон. Автоматическая раскладка сохраняет до пяти входов и общий микс. |
| Оставить последние 30 секунд | Включите **Мгновенный повтор**, выберите 30 секунд и запустите захват. Нажмите **Сохранить клип** после нужного события. Диапазон буфера от 15 секунд до 20 минут. |
| Сохранить короткий или длинный повтор одной клавишей | В **Горячих клавишах** назначьте короткое нажатие для одного клипа, удержание от 600 мс для другого. Порог настраивается. |
| Найти ролик в большой коллекции | С 0.8.4 откройте **Клипы → Добавить**, вставьте путь к папке. В **Сведениях** укажите игру, теги и альбомы. Ищите по названию и дате. |

<p align="center"><img src="media/clips-ru.png" width="832" alt="Библиотека клипов с поиском и демонстрационными видео"></p>

Исходники остаются на диске. **Корзина** в Silune убирает клип из списка, место при этом не освобождается. Для удаления файла повтора нужен отдельный шаг с подтверждением. Перед отправкой видео проверьте каждую звуковую дорожку. Чат может остаться на отдельной дорожке, даже когда его нет в общем миксе.

## Обновление и возврат

1. Остановите запись, дождитесь сохранения MP4 и полностью закройте Silune. Сохраните прежний MSI и личную копию папки `%LOCALAPPDATA%\Pupue`. Если видео лежат в другой папке, сохраните их отдельно.
2. Запустите проверенный MSI. По умолчанию программа устанавливается в `%LOCALAPPDATA%\Programs\Silune`. Откройте Silune, проверьте папку вывода, сочетания клавиш и ролик из Lab.
3. Для возврата снова закройте Silune. Сохраните новые данные отдельно, удалите новую версию, установите прежнюю и верните исходную копию данных под той же учётной записью Windows.

## Помощь

- **Вместо изображения чёрный кадр**. Проверьте другой источник и тестовый ролик Lab. Защищённые окна могут не предоставлять кадры для записи.
- **Не удаётся начать запись**. Проверьте свободное место в папке вывода. Проверьте кодировщик в Lab и выберите другой профиль качества.
- **Главное окно не открывается**. Проверьте Microsoft Edge WebView2 Runtime и запустите `Silune.exe --silune` после полного выхода из приложения.

[Поддержка](SUPPORT.md) · [Команды CLI](docs/CLI.ru.md) · [Конфиденциальность](PRIVACY.md) · [Сообщить об ошибке](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Безопасность](SECURITY.md)

## Сборка из исходников

Для настольного приложения нужны Windows x64, стабильный Rust MSVC, Visual Studio Build Tools с C++, Windows SDK и Node.js с npm. Закройте Silune перед проверками. Запустите команды из корня репозитория.

```powershell
npm ci --prefix frontend
node --test (Get-ChildItem frontend -File -Filter *.test.mjs).FullName
npm run build --prefix frontend
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release --bin pupue
.\target\release\pupue.exe --version | Out-String
```

Cargo собирает `pupue.exe`. При упаковке файл получает имя `Silune.exe`. Для проверки сайта выполните `node site/build.mjs`, затем `node --test site/test.mjs` и откройте `site/dist/ru/index.html`.

Перед первой правкой прочитайте [правила участия](CONTRIBUTING.md). К исправлению приложите тест, к изменению интерфейса — скриншот с демонстрационными данными. Уберите из примеров серийные номера, профили и личные пути.

[Архитектура](docs/engineering/ARCHITECTURE.md) · [Интерфейс](https://github.com/kyomi-ml/Silune/blob/master/frontend/README.md) · [Сайт](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [Упаковка MSI](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Подготовка выпуска](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Лицензии

Silune распространяется по [GPL-3.0-or-later](LICENSE). Условия исходного кода Pupue и порта Unibot приведены в [MIT](LICENSE-MIT-PUPUE.txt) и [NOTICE-UNIBOT](NOTICE-UNIBOT.md). См. также [сторонние компоненты](THIRD_PARTY_NOTICES.md) и [лицензии интерфейса](frontend/LICENSES.txt). Локальная копия доступна через `Silune.exe --licenses`.
