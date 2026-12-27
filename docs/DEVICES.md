# Silune device catalogue / Каталог устройств

[Browse the records](../site/catalog.mjs) · [Run the local site](../site/README.md) · [Submit a device report](https://github.com/kyomi-ml/Silune/issues/new?template=device.yml)

## What the status means

| Status | Evidence | Current example |
| --- | --- | --- |
| Bench check | An identified test, hardware revision or firmware and observed outcome. Applies only to the described scenario. | [Arduino Leonardo, v8 build 26969](engineering/QA-5.0.0.md) |
| Reference setup | The project documents this combination. Test coverage of each revision remains open. | [SteelSeries Rival 3 and USB Host Shield 2.0](../README.en.md) |
| Illustration only | Artwork used in a preview. This label makes no compatibility claim. | Finalmouse ULX and ZOWIE XL2586X |

A product photo cannot identify attached hardware. A display refresh rate, a screen capture rate and the number of pointer events delivered by a browser are different measurements.

The desktop candidate reconstructs a [Finalmouse ULX Lion / Medium](ULX.md) measuring 121.3 mm long, 62 mm wide and 37 mm high with a 56.8 mm grip width. The [ZOWIE XL2586X](ZOWIE.md) viewer depicts the 540 Hz monitor. Both models use published dimensions without manufacturer CAD files. See the [6.0.0 preview](../media/silune-6.mp4).

## Choose the right test

| Question | Suggested check | Record |
| --- | --- | --- |
| Does Windows see button and wheel input? | Open [Silune Lab in the local 6.0.0 candidate](SILUNE-6.md#en). Run one mouse test with the pointer inside the area. | Mouse model, connection, duration, observed button states and wheel directions |
| Does the controller report a connected mouse? | Open the [5.0.0 offline editor](../README.en.md#choose-a-setup) and select **Подключение → Проверить подключение**. | Board model, firmware, protocol and reported mouse state |
| Does the display show a visible issue? | Try solid colours, the gradient or moving bar in the local 6.0.0 Lab window. | Display model, resolution, refresh rate reported by Windows and visual observation |

Use the same connection type when comparing runs. Keep direct USB, wireless receivers and board-mediated input in separate reports. The website's browser grid is a quick event check. A successful browser run cannot establish controller compatibility. The 3D viewer's model selector changes the illustration only.

## Submit a result

1. Check the [existing reports](https://github.com/kyomi-ml/Silune/issues?q=is%3Aissue%20%22%5Bdevice%5D%22). Select one exact model and connection type.
2. Record the Silune version and build, Windows version, board and firmware if used, and whether the mouse was connected directly or through an adapter.
3. List the minimum steps, expected result and observed result, including failures and limitations. A short repeatable observation is more useful than a score.
4. Remove device serials, names, private paths, full profiles, keys and raw logs. Review any screenshots. Submit only the details you want public. Report vulnerabilities through [the private channel](../SECURITY.md).
5. File a [device report](https://github.com/kyomi-ml/Silune/issues/new?template=device.yml). The optional form on the community page prepares text locally. It never submits on your behalf.

To propose a catalogue change, edit `site/catalog.mjs` and add a unique lower-case slug, model name, type, evidence category, source, short result and scope. Provide both English and Russian copy. Scope the result to the tested setup. Link to evidence that someone else can inspect. Build the site and run its link checks before opening the pull request. Never promote an illustration to tested status based solely on a brand match.

## Как читать каталог

- **Проверено на стенде** — есть описание теста, версия оборудования или прошивки и фактический результат. Вывод относится только к этому сценарию.
- **Базовая конфигурация** — проект описывает сочетание устройств. Совместимость всех ревизий требует отдельных проверок.
- **Только иллюстрация** — изображение в интерфейсе. По нему нельзя определить подключённую модель или подтвердить её совместимость.

Модель [Finalmouse ULX Lion / Medium](ULX.md) имеет длину 121,3 мм, максимальную ширину 62 мм, высоту 37 мм и ширину хвата 56,8 мм. Для экрана выбран [ZOWIE XL2586X](ZOWIE.md) на 540 Гц. Обе модели в настольном редакторе воссозданы по опубликованным размерам без заводских CAD-файлов. [Посмотреть 6.0.0](../media/silune-6.mp4)

Для отчёта укажите одну модель, тип подключения, версию Windows и приложения. Если есть плата, добавьте версию прошивки. Опишите шаги, ожидаемый результат и то, что произошло. Сообщайте и о неудачных проверках. Не смешивайте частоту обновления монитора, частоту захвата и число событий браузера.

## Как выбрать проверку

| Что проверить | Где | Что записать |
| --- | --- | --- |
| Приходят ли в окно нажатия и прокрутка | В [локальной версии 6.0.0](SILUNE-6.md#ru) откройте **Silune Lab → Мышь**. Проведите один тест внутри поля. | Модель, подключение, длительность теста, состояния кнопок и направления прокрутки |
| Видит ли плата подключённую мышь | В [автономном редакторе 5.0.0](GUIDE.ru.md#два-режима) откройте **Подключение → Проверить подключение** | Модель платы, прошивку, протокол и состояние мыши |
| Видны ли дефекты изображения | В локальной версии 6.0.0 откройте **Silune Lab → Экран** и выберите заливку, градиент или движущуюся полосу | Модель монитора, разрешение, частоту по данным Windows и наблюдаемый эффект |

Прямое USB-подключение, беспроводной приёмник и подключение через плату описывайте отдельно. Сетка на сайте помогает увидеть события браузера. Для подтверждения совместимости с платой нужна отдельная проверка. Выбор модели в 3D-просмотре меняет только иллюстрацию.

Уберите серийные номера, ключи, персональные пути, полные профили и сырые журналы. Проверьте снимки экрана. Черновик на странице сообщества формируется в браузере. В [форму GitHub](https://github.com/kyomi-ml/Silune/issues/new?template=device.yml) данные переносит сам автор. Уязвимости отправляйте [приватно](../SECURITY.md).

Чтобы предложить изменение каталога, дополните [site/catalog.mjs](../site/catalog.mjs). Добавьте уникальный идентификатор в нижнем регистре, тип, модель, статус и ссылку на воспроизводимую проверку или документацию. Кратко опишите результат и границы проверки на русском и английском языках. Затем [пересоберите сайт и проверьте ссылки](../site/README.md).
