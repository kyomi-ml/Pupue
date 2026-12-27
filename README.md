<p align="center"><img src="assets/branding/silune.svg" width="72" alt=""></p>
<h1 align="center">Silune</h1>
<p align="center"><strong>Проверка мыши и экрана, профили и диагностика Arduino Leonardo для Windows</strong></p>
<!-- stable-buttons -->
<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.msi"><strong>Скачать Silune 7.0.0 · Windows x64</strong></a>　·　<a href="https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.zip">Версия в ZIP</a>　·　<a href="README.en.md">English</a></p>

[![Обзор Silune 7.0.0 с демонстрационными данными](media/overview-7.png)](docs/SILUNE-7.md#ru)

<p align="center"><a href="https://github.com/kyomi-ml/Silune/releases/download/v6.0.0/silune-6.mp4">6.0 · Видео со звуком · 48 с · 1080p60</a>　·　<a href="#интерфейс">Скриншоты</a>　·　<a href="docs/SILUNE-7.md#ru">Руководство</a>　·　<a href="CHANGELOG.md">История версий</a></p>

[Сайт](https://kyomi-ml.github.io/Silune/ru/) · [Видео со звуком за 15 секунд](https://kyomi-ml.github.io/Silune/assets/silune-short.mp4) · [Тесты Windows](https://github.com/kyomi-ml/Silune/actions/workflows/ci.yml) · [Проверка загрузки](https://github.com/kyomi-ml/Silune/actions/workflows/verify-published.yml)

**Silune 7.0.0 для Windows** добавляет 15-секундный тест, сравнение отчётов и локальные копии с проверкой. Приложение работает с уже настроенной платой. Образ и мастер прошивки исключены из Windows-пакета. [Руководство для 7.0.0](docs/SILUNE-7.md#ru) · [Проверить мышь в браузере](https://kyomi-ml.github.io/Silune/ru/lab/)

**Silune** показывает, какие движения, нажатия и прокрутку получает окно Windows. В Silune Lab можно сравнить два теста мыши и проверить экран на однотонных заливках. Редактор профилей и лаборатория работают локально, без платы и регистрации.

При подключении совместимой платы Arduino Leonardo приложение работает в трее. Компьютер читает выбранную область экрана, а плата обрабатывает сигналы мыши. В «Обзоре» видны состояние соединения, версия прошивки и протокол.

<!-- downloads -->
## Скачать Silune 7.0.0

**Стабильный выпуск для Windows x64.** Для графического редактора нужен Microsoft Edge WebView2 Runtime. Выберите один из трёх файлов.

| Файл | Когда выбрать | Проверка |
| --- | --- | --- |
| [**Установщик MSI**](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.msi) | Для обычной установки или обновления. В меню «Пуск» появится Silune | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.msi.sha256) |
| [Архив ZIP](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.zip) | Для запуска из папки. Распакуйте архив целиком, чтобы читать инструкции и смотреть ролик локально | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.zip.sha256) |
| [Silune.exe](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune.exe) | Для запуска одним файлом без установки и сопроводительных материалов | [SHA-256](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune.exe.sha256) |

**Обновляетесь с Pupue?** Сохраните изменения и завершите сеанс через «STOP и выход» в трее. Сделайте приватную копию `%LOCALAPPDATA%\Pupue` и сохраните старый установщик. [Как обновиться и вернуться к прежней версии](#обновление-и-возврат)

<a id="verify"></a>
<details>
<summary>Как проверить загрузку перед запуском</summary>

У файлов Windows нет подписи издателя Authenticode. Скачайте контрольную сумму из нужной строки таблицы и положите оба файла в одну папку. Откройте в ней PowerShell. Если вы выбрали ZIP или EXE, замените имя файла в первой строке.

```powershell
$file = ".\Silune-7.0.0-windows-x64.msi"
$expected = ((Get-Content -Raw -LiteralPath "$file.sha256" -ErrorAction Stop).Trim() -split '\s+')[0]
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw "Сумма не совпала. Не запускайте файл." }
"SHA-256 совпадает"
```

Сумма проверяет целостность файла. Для проверки происхождения сборки через GitHub CLI выполните `gh attestation verify $file --repo kyomi-ml/Silune`. В [выпуске 7.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v7.0.0) также доступны подписанный манифест `pupue.release.json` и перечень зависимостей `pupue.sbom.json`.

</details>
<!-- /downloads -->

## Первый запуск

1. **Откройте Silune** через меню «Пуск» после установки MSI или запустите `Silune.exe` из распакованной папки. На чистом профиле мастер предложит выбрать язык, посмотреть устройства и настроить масштаб.
2. **Попробуйте Silune Lab → Мышь.** Выберите 15 секунд и нажмите «Начать». Двигайте мышь внутри поля, нажимайте кнопки и прокручивайте колесо. Сохраните результат в «Отчётах», повторите тест и выберите две записи для сравнения.
3. **Проверьте экран.** В Silune Lab → Экран переключайтесь между заливками, градиентом и движущейся полосой. Нажмите `Esc`, чтобы выйти из развёрнутого режима.
4. **Сохраните профиль.** В разделе «Профили» дайте набору имя, добавьте теги или заметку. При импорте отметьте нужные поля, просмотрите изменения в черновике и нажмите «Применить».

При повторном запуске приложение может открыться в трее. Левый щелчок по значку открывает редактор, правый — меню быстрых действий. Для автономного запуска завершите активный сеанс и выполните в папке приложения следующую команду.

```powershell
.\Silune.exe --silune
```

В автономном редакторе выберите **Подключение → Проверить подключение** для разового запроса состояния платы. Если хотите использовать отдельный тестовый профиль, следуйте [инструкции](docs/SILUNE-6.md#ru).

## Интерфейс

| [Обзор](media/overview-7.png) | [Silune Lab](media/lab-7.png) |
| --- | --- |
| [![Состояние платы и параметры устройства](media/overview-7.png)](media/overview-7.png) | [![Лаборатория проверки ввода](media/lab-7.png)](media/lab-7.png) |
| **[Профили](media/profiles-7.png)** | **[Настройки](media/settings-7.png)** |
| [![Именованные наборы и папки](media/profiles-7.png)](media/profiles-7.png) | [![Масштаб, компактное окно, язык и звуки](media/settings-7.png)](media/settings-7.png) |

В [ролике 6.0](media/silune-6.mp4) и на скриншотах используются демонстрационные данные. Finalmouse ULX и ZOWIE XL2586X показаны как статичные иллюстрации. Фактический режим дисплея сообщает Windows. В базовую конфигурацию проекта входят SteelSeries Rival 3, Arduino Leonardo и USB Host Shield 2.0. [Проверенные устройства](docs/DEVICES.md)

**Как читать цифры.** Герцы монитора показывают, как часто обновляется экран. FPS захвата задаёт частоту чтения области. В Silune Lab счётчик «Событий / с» отражает частоту движения, которую видит окно. Для определения частоты опроса USB нужен отдельный замер. [Методика тестов и экспорт отчётов](docs/LAB.md)

### Быстрые действия

| Задача | Где искать |
| --- | --- |
| Найти параметр и применить правки | `Ctrl+K` открывает поиск, `Ctrl+S` применяет черновик, `Ctrl+Z` и `Ctrl+Y` отменяют и повторяют правку |
| Сравнить два теста | **Silune Lab → Отчёты**. Сводку можно сохранить в JSON, CSV, PNG или PDF |
| Уменьшить окно | В **Настройках** выберите размер виджета и откройте компактное окно. Доступны Nano, Mini, Compact и обычный размер |
| Проверить плавность окна | **Диагностика** запускает трёхсекундный замер интервалов между кадрами и нагрузки основного процесса |
| Найти обновление | В **Настройках** выберите канал и запустите проверку вручную |

## Обновление и возврат

Перед обновлением закройте Silune и скопируйте `%LOCALAPPDATA%\Pupue` в личную папку. При первом обычном запуске с исправным профилем Silune 7.0.0 также создаёт `upgrade-backups\before-v7.0`. Туда входят переносимые параметры, а при наличии ещё и оформление, положение окна, наборы и черновик. Для сохранения ключей и отчётов Lab нужна полная копия папки данных.

В Silune исполняемый файл называется `Silune.exe`. MSI по умолчанию устанавливает его в `%LOCALAPPDATA%\Programs\Silune`. Все варианты поставки используют прежнюю папку данных `%LOCALAPPDATA%\Pupue`. Оставьте её на месте.

1. После резервного копирования установите новый MSI поверх прежней MSI-версии. Если пользовались ZIP, распакуйте новый архив в отдельную папку.
2. В папке приложения выполните `.\Silune.exe --selftest --deep`, затем откройте `.\Silune.exe --silune` и проверьте профиль. Если редактор предложит восстановить черновик, просмотрите правки перед применением.
3. Для возврата завершите Silune и сохраните новые данные отдельно. Удалите новый MSI и установите прежний или вернитесь к предыдущей папке ZIP. Если нужно восстановить профиль, используйте свою копию в той же учётной записи Windows. В [версии 5.0.0](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) файл называется `pupue.exe`.

Обновление приложения оставляет прошивку платы без изменений. В рабочем сеансе красная кнопка скрывает окно. Для полной остановки используйте **«STOP и выход»** в трее.

## Если что-то пошло не так

- **Редактор не открывается.** Проверьте WebView2 Runtime. После завершения сеанса можно открыть классический редактор командой `.\Silune.exe --control-center`.
- **Нужна диагностика.** В папке приложения выполните `.\Silune.exe --doctor`. Для отдельной проверки подключённой платы используйте `.\Silune.exe --board-status` после завершения других сеансов.
- **STOP не подтверждён.** Оставьте сеанс на паузе, проверьте подключение USB и дождитесь подтверждения остановки.

[Руководство](docs/GUIDE.ru.md) · [Поддержка](SUPPORT.md) · [Команды CLI](docs/CLI.ru.md) · [Конфиденциальность](PRIVACY.md) · [Сообщить об ошибке](https://github.com/kyomi-ml/Silune/issues/new/choose) · [Безопасность](SECURITY.md)

## Сборка из исходников

Понадобятся Windows x64, стабильный Rust MSVC, Visual Studio Build Tools с C++, Windows SDK и Node.js с npm. Для сборки прошивки используется PlatformIO. Закройте приложение перед тестами, чтобы оно освободило профиль. Запустите команды из корня репозитория.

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

Cargo сохраняет имя цели `pupue`. При упаковке файл получает имя `Silune.exe`. Для воспроизведения 7.0.0 используйте [тег v7.0.0](https://github.com/kyomi-ml/Silune/tree/v7.0.0). Для проверки сайта выполните `node site/build.mjs`, затем `node --test site/test.mjs` и откройте `site/dist/ru/index.html`.

Перед первой правкой прочитайте [правила участия](CONTRIBUTING.md). К исправлению приложите тест, к изменению интерфейса — скриншот с демонстрационными данными. Уберите из примеров серийные номера, профили и личные пути.

[Архитектура](docs/engineering/ARCHITECTURE.md) · [Интерфейс](https://github.com/kyomi-ml/Silune/blob/master/frontend/README.md) · [Сайт](https://github.com/kyomi-ml/Silune/blob/master/site/README.md) · [Упаковка MSI](https://github.com/kyomi-ml/Silune/blob/master/packaging/msi/README.md) · [Подготовка выпуска](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md)

## Лицензии

Silune распространяется по [GPL-3.0-or-later](LICENSE). Условия исходного кода Pupue и порта Unibot приведены в [MIT](LICENSE-MIT-PUPUE.txt) и [NOTICE-UNIBOT](NOTICE-UNIBOT.md). См. также [сторонние компоненты](THIRD_PARTY_NOTICES.md) и [лицензии интерфейса](frontend/LICENSES.txt). Локальная копия доступна через `Silune.exe --licenses`.
