# Запись в Silune · Recording in Silune

[Русский](#ru) · [English](#en)

<a id="ru"></a>
## Запись экрана и звука

Откройте **Silune** в меню «Пуск» и выберите **Запись** в главном меню. Начиная с 0.8.1 все настройки, запись и проверки находятся в одном окне. Для записи не нужны плата, учётная запись или сеть.

<p align="center"><img src="../media/studio-ru.png" width="832" alt="Главное окно с выбором источника и кнопками записи"></p>

1. В строке **Источник** выберите экран или отдельное окно. Экран включает видимые уведомления и другие открытые программы. Для приватной записи выберите окно. Его закрытие завершает запись. Рабочий стол не подставляется на место закрытого окна.
2. В **Качестве** выберите профиль. Начните с 1080p60 на GPU. Для слабой системы доступны 720p30 и 1080p30. Включите **Показывать курсор**, если в видео нужен указатель. При отсутствии аппаратного H.264 можно явно выбрать 720p30 на CPU. Этот режим нагружает процессор.
3. **Звук** и **Микрофон** изначально выключены. Выберите нужные источники. Прочитайте раздел о дорожках ниже перед записью разговора.
4. В разделе **Папка записи** проверьте путь для сохранения. Исходная папка находится в «Видео» под именем Silune. Выберите локальный диск с запасом места. При 20 Мбит/с планируйте примерно 9 ГБ на час видео плюс аудио. Размер зависит от содержимого.
5. Нажмите **Начать запись**. Обычное сворачивание оставляет запись активной. Пауза освобождает источник видео и останавливает аудио. Продолжение исключает промежуток паузы из времени фильма. Остановите запись и дождитесь сообщения о сохранении. Пока запись идёт, у пункта «Запись» виден индикатор. Переключение между разделами не прерывает запись.

**Чтобы проверить без захвата экрана**, выберите **Silune Lab → Проверить запись**. Создаётся шестисекундный ролик с синтетическим видео и тремя различимыми сигналами. Ничего не воспроизводится в колонках. Готовый файл содержит звук. Перед его просмотром проверьте громкость.

### Область, дисплеи и снимки

После выбора окна или экрана откройте **Область захвата**. Задайте отступы слева и сверху, ширину и высоту в физических пикселях. Координаты отсчитываются от выбранного источника. **Весь источник** сбрасывает рамку. Если окно стало меньше рамки, Studio остановит запись. Область и источник сбрасываются при закрытии приложения.

- Чтобы сменить окно в одном файле, поставьте запись на паузу, выберите новый источник и продолжите. При записи звука приложения доступны только окна того же процесса. Для смены звуковой привязки начните отдельную запись.
- Игра в окне или без рамки выбирается по названию окна. Если игра не отдаёт кадры в эксклюзивном режиме, перейдите в оконный режим. Захват экрана включает всё видимое, в том числе всплывающие сообщения.
- **Все экраны** доступно для двух и более дисплеев, максимум восьми. Порядок и отступы соответствуют расположению в Windows. Пустые участки чёрные. После изменения конфигурации дисплеев проверьте выбор заново.
- Для обычной записи используйте первый вариант дисплея. Дополнительный вариант [DXGI](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api) подходит для одного экрана без поворота. Видимость указателя зависит от драйвера. Для управления видимостью курсора выберите стандартный режим.
- Кнопка с камерой сохраняет выбранную область в PNG с исходным разрешением. Нажмите её до или во время записи. Снимки не запрашивают микрофон.

В меню **Качество** можно задать разрешение, частоту в кадрах в секунду и битрейт в кбит/с. Например, для 20 Мбит/с укажите 20000. Оба размера должны быть чётными. Возможности конкретного кодировщика могут быть ниже предельных значений полей.

### Горячие клавиши

В разделе **Запись → Горячие клавиши** нажмите **Добавить сочетание**. Выберите действие и способ срабатывания. Задайте клавишу и модификаторы в списке или нажмите **Назначить** и введите сочетание. **Esc** отменяет ввод. Сохраните изменения кнопкой **Применить**.

- **Нажатие** выполняет действие один раз. Если на тех же клавишах есть удержание, короткое действие сработает при отпускании до порога.
- **Удержание** выполняет второе действие один раз через 100–5000 мс. Порог задаётся в поле **Удерживать, мс**. Удержание не создаёт серию клипов.
- **Пока держу** доступно для записи. Укажите 0 мс для запуска сразу либо задайте задержку. Отпускание останавливает только сеанс, запущенный этим сочетанием. Если на сочетании есть короткое действие, нужен ненулевой порог.

Например, включите 90-секундный буфер. Добавьте два действия **Сохранить клип** на **Ctrl + Alt + F5**. Для нажатия выключите **По длине буфера** и введите **15** в поле **Длина клипа, с**. Для удержания оставьте **По длине буфера** и укажите **600** мс. При коротком нажатии получите последние 15 секунд, при долгом — до 90. Пока буфер наполняется, сохранится доступная часть.

Можно настроить до 24 сочетаний. В готовых наборах **Ctrl + Alt** и **Ctrl + Shift** клавиша **F8** запускает или останавливает запись, **F9** управляет паузой, **F10** сохраняет снимок. Клавиши действуют и при свёрнутом окне. При первой установке они выключены. Если другое приложение заняло сочетание, измените его. Боковые кнопки мыши по-прежнему действуют в других программах. Оставьте кнопку триггера свободной. После выхода из Silune все сочетания освобождаются.

### Повторы и метки

1. Выберите источник и нужный звук. В разделе **Запись → Мгновенный повтор** включите **Хранить последние кадры**. Выберите SSD или RAM.
2. Укажите длительность от 15 секунд до 20 минут. При необходимости включите **Сохранять весь сеанс**. Нажмите **Применить**. Без этой опции Silune сохраняет только запрошенные клипы. Остановка очищает несохранённый буфер.
3. Нажмите **Запустить буфер** или **Начать запись**. В игре используйте горячие клавиши или выберите **Сохранить клип** под таймером. Пока буфер наполняется, доступна более короткая запись.
4. В готовых наборах горячих клавиш **F5** с выбранными модификаторами сохраняет 15 секунд, **F6** использует длину буфера, **F7** добавляет метку. Метки сохраняются рядом с видео в `.mp4.silune.json` относительно начала конкретного файла. Переносите оба файла вместе.

Клип копирует готовые кадры и все звуковые дорожки без повторного сжатия. Начало сдвигается к предыдущему ключевому кадру. После сохранения под таймером показаны фактическое начало и конец клипа в секундах от начала записи. При сохранении на паузе завершение экспорта может ждать продолжения или остановки. Не закрывайте процесс принудительно, пока сохраняются клипы.

Для экономии оперативной памяти выберите SSD. При записи всего сеанса на диск повторы читают готовые фрагменты из того же файла. Иначе на диске используются временные фрагменты в папке записи. Оставьте место для буфера, всех экспортов и запаса 512 МиБ. На 20 Мбит/с за 20 минут набирается примерно 3 ГБ видео. Объём рядом с длительностью рассчитан с учётом звука и двух дополнительных секунд. У RAM есть отдельный лимит 96 МиБ для сжатых данных, помимо памяти кодировщика и приложения. Если профиль не помещается, уменьшите длину или битрейт либо выберите SSD. На пиках битрейта доступная длина в RAM может сокращаться.

### Как устроены аудиодорожки

| Выбор | Что попадает в MP4 |
| --- | --- |
| Звук и микрофон выключены | Только видео |
| Только приложение | Звук процесса выбранного окна и его дочерних процессов |
| Системный звук | Всё, что выводится на выбранное по умолчанию устройство, включая уведомления |
| Системный звук + микрофон | 1. Микс, 2. Системный звук, 3. Микрофон |
| Приложение и остальной звук + микрофон | 1. Микс, 2. Приложение, 3. Остальные программы, 4. Микрофон |

При одном источнике создаётся одна AAC-дорожка. При нескольких Silune автоматически сохраняет микс первым и каждый вход отдельно. Редактору нужны либо отдельные входы, либо микс. Если проигрывать всё одновременно, звук удвоится. В режиме «Приложение и остальной звук» вторая группа исключает дерево выбранного процесса, но включает звуки других приложений. Для записи одной игры без фоновых разговоров выберите «Только приложение». Окна одного процесса не имеют независимого звука.

При смене окна выбор звука приложения сбрасывается. После перезапуска заново выбираются источник и разрешения на звук. Папка и профиль качества сохраняются в `capture-v1.json` рядом с пользовательскими настройками. Заголовки окон, аудио и кадры не записываются в этот файл. Обрыв устройства оставляет тишину на его дорожке. Подключите устройство и начните новый сеанс.

<a id="mixer-ru"></a>

### Настройка микшера

Пример с игрой, голосовым чатом и микрофоном.

1. В главном окне нажмите **Выбрать источник**, выберите окно игры и установите **Звук → Только приложение**. Включите **Микрофон**, если нужен микрофон Windows по умолчанию.
2. Откройте **Микшер → Программы и устройства**. Выберите **Голосовой чат**, затем активное приложение из списка и нажмите **Добавить источник**. Голосовой чат означает звук выбранной программы целиком. Silune не распознаёт отдельных участников разговора.
3. Проверьте перечень **Дорожки файла**. До пяти входов помещаются в шесть дорожек вместе с миксом. Системный выход уже содержит звук открытых приложений. Чтобы не записать их дважды, Silune запрещает сочетать его с отдельными программами.
4. Нажмите на имя канала. Задайте громкость от 0 до 400 %, моно или стерео и задержку от 0 до 2000 мс. Параметры применяются кнопкой **Применить**. Кнопка динамика сразу выключает канал на всех его дорожках. Проверяйте уровень при усилении выше 100 %.
5. Если звук нужен только для монтажа, выключите **Разделять автоматически**, оставьте одну из дорожек A–E и снимите **Микс**. Оставьте хотя бы один другой канал в миксе. Одна буква у двух ручных входов объединяет их. Автоматический вход использует свободную букву.

![Микрофон с задержкой и клавишей F7](../media/recording-mixer-ru.png)

**Говорить при удержании** открывает микрофон на время нажатия. Назначьте свободную клавишу и при необходимости модификаторы. Отпускание очищает отложенный звук. Клавиша и маршрутизация меняются до старта.

Для прослушивания подключите наушники, выберите их в **Программы и устройства → Наушники**, затем разрешите прослушивание на канале микрофона. Для защиты от повторной записи доступен только набор из микрофонов и отдельных приложений. Начинайте с низкой громкости. При потере наушников Silune не переключается на динамики.

Во время активной записи в других разделах доступны таймер и быстрые действия. Откройте **Запись**, чтобы поставить метку или сохранить клип. Уровни звука показаны в микшере.

![Запись с меткой и буфером повтора](../media/recording-active-ru.png)

После выхода сохраняются громкость, моно, задержка и выключение звука стандартных каналов. Разрешения, привязки процессов и устройств, раскладка дорожек и прослушивание действуют в текущем сеансе. Скрытие чата из микса не удаляет его из файла. Перед отправкой удалите лишние дорожки при экспорте.

### Источник и видеокарта в 0.8.4

Начиная с 0.8.4, главное окно Silune работает на Rust через Direct2D и DirectWrite. Браузерный движок для приложения больше не нужен. При обновлении сохраняются локальные настройки и записи. Прозрачность и движение настраиваются в **Настройках**, а Ctrl+K открывает поиск команд.

Выберите окно или дисплей. В обзоре нажмите **Показать кадр**, чтобы проверить границы. Один кадр берётся только по запросу. После смены источника или области обновите его. Показ кадра не начинает запись и не сохраняет снимок на диск.

В **Запись → Качество** доступен автоматический выбор GPU или выбор конкретной карты. Проверьте её в **Silune Lab → Проверить GPU**. Тест создаёт двухсекундный ролик с синтетическим изображением. В автоматическом режиме Silune может использовать другой совместимый адаптер. При ручном выборе ошибка карты не переключит запись на другой GPU или CPU. Если кодировщик недоступен, проверьте автоматический режим или профиль 720p30 на CPU.

### Библиотека клипов в 0.8.4

<p align="center"><img src="../media/clips-ru.png" width="832" alt="Клипы, поиск и избранное на демонстрационных данных"></p>

- Откройте результат с главной или в **Клипах**. Проигрыватель открывается в этом окне, звук изначально выключен. Для выхода нажмите **Назад** или Escape. Воспроизведение импортированных файлов зависит от формата и доступных в Windows кодеков.
- В **Добавить** вставьте абсолютный путь к локальному файлу или папке. Обрабатывается один уровень папки. Поддерживаются MP4, MOV и M4V. Сетевые папки и ссылки на другое расположение пропускаются. **Найти записи** проверяет папку вывода. Незавершённый поиск можно остановить и повторить.
- В **Сведениях** укажите название, игру, теги и альбомы. Разделяйте теги и альбомы запятыми. Поиск и фильтры работают вместе. Дата использует местное время изменения файла. Избранное отмечается сердцем.
- Лимит в МиБ применяется к выбранной папке. Ноль оставляет его выключенным. При сохранении или применении лимита в корзину Silune могут попасть старые повторы без защиты и отметки «Избранное». **Корзина** скрывает их из обычного списка и позволяет восстановить. Фактический размер папки не уменьшается, пока файл не удалён.
- Удаление файла доступно после отдельного подтверждения для собственного незащищённого повтора Silune в корзине. Внешние файлы защищены. Соседний файл меток может остаться на диске. При нехватке места проверьте свободный объём перед новой записью.
- Если папка перенесена, выберите старый путь в **Добавить → Папки и место** и нажмите **Найти перенесённую папку**. Укажите новую папку с исходными видео. Silune проверяет совпадение файлов и защищает их как внешние. Резервную копию делайте после выхода, включая файлы `clips-v1.sqlite3*` в `%LOCALAPPDATA%\Pupue` и сами видеоролики.

### Правила приложений, моменты и слои в 0.8.5

**Автозапись.** В разделе **Запись** выберите окно приложения, качество, границы, курсор и при необходимости **Мгновенный повтор**. Откройте **Правила приложений → Создать по выбранному окну**. Укажите понятное название. Включите **Автозапись** и при необходимости **Разрешить звук приложения**. Нажмите **Применить**. По умолчанию оба разрешения выключены. Правило запоминает путь к программе и настройки видео на момент создания. Оно действует при следующих запусках Silune. При переносе программы или смене области создайте новое правило.

- Silune должна быть запущена. После 1–15 секунд в фокусе начинается запись конкретного окна. Другие окна и рабочий стол не подставляются при ошибке. Любое подходящее окно той же программы может запустить запись, учитывайте это для браузеров и редакторов.
- Можно дождаться закрытия окна или остановить запись через 2–120 секунд после потери фокуса. Возврат в приложение отменяет отсчёт. Во время записи в шапке виден счётчик. Для повтора без полной записи показано кольцо, на паузе две полоски.
- Ручная остановка блокирует следующий старт для этого процесса до его перезапуска, перезапуска Silune или команды **Снова разрешить для остановленных приложений**. Чтобы отключить автозапись постоянно, выключите правило или удалите его. Параметры ручной записи восстановятся автоматически.
- Автозапись не включает микрофон, звук других программ, прослушивание, камеру и отображение клавиш. Отдельно разрешённый звук приложения включает его дочерние процессы.

**Моменты и клипы.** Включите повтор и выберите **Сохранять клип при добавлении метки**. Используйте кнопку метки или назначенную клавишу. Без повтора останется только метка. Первое событие запрашивает сохранение доступной части предыдущего видео. Следующие события за три секунды ставят метки без новых запросов. Два события на одном кадре считаются одной меткой. Для ручного сохранения используйте кнопку повтора в любое время.

**Голос.** Во время записи откройте **Моменты и клипы**, введите фразу из 2–6 слов и разрешите микрофон. Дождитесь готовности. Распознавание Windows работает локально, требует установленного речевого компонента для выбранного языка и доступа к микрофону. Эта команда не включает дорожку микрофона в микшере. После паузы, смены источника или завершения записи разрешение нужно дать заново.

**События Counter-Strike 2.** Экспериментальная поддержка ограничена увеличением счётчика устранений локального игрока во время активного раунда. В **Моменты и клипы → Создать файл интеграции CS2** вставьте полный путь к папке `game\csgo\cfg` в установленной игре. Silune создаст `gamestate_integration_silune.cfg` только если такого файла ещё нет. Не публикуйте его, он содержит локальный ключ. Включите **Отмечать устранения в CS2**, перезапустите игру и записывайте её окно. Для событий игры и голосовой команды достаточно включить повтор, переключатель ручных меток не требуется. Чтобы отключить интеграцию, завершите запись и выключите переключатель. Чтобы прекратить отправку из игры, уберите только созданный файл из папки и перезапустите игру. Другие игры поддерживают ручную метку и повтор. Проверка событий проводилась на тестовых данных.

**Слои записи.** Перед ручной записью выберите источник и откройте **Слои записи**. Разрешите стрелки и кнопки мыши для выбранного окна или нажмите **Найти камеры**, выберите камеру и угол изображения. Нажмите **Применить**. Слои попадают в видео и повторы. Проверяйте их перед публикацией. Отображение ввода ограничено четырьмя стрелками и левой и правой кнопками мыши в активном окне. Буквы и цифры не читаются. Пауза освобождает камеру до продолжения, смена источника или окончание ручной записи сбрасывает выбор. При недоступной камере основная запись продолжается. Если речевой компонент не установлен, используйте обычную метку.

<a id="edit-ru"></a>
### Монтаж в 0.8.6

1. Откройте **Клипы**, выберите MP4 и нажмите **Монтаж**. Для проверки на знакомом примере создайте клип через **Silune Lab → Проверить запись**. Ещё один вариант входа в редактор — кнопка с ножницами на карточке.
2. Нажмите пробел для просмотра. Стрелки ← и → перемещают курсор на один кадр выбранной частоты экспорта. Предпросмотр уменьшен и отключает звук. Нажмите **Разделить** на границе нужного эпизода и удалите лишний фрагмент. Меняйте порядок стрелками под шкалой или выберите **Добавить клип**.
3. Для точных границ откройте **Изменить → Обрезка**. Начало включается, конец исключается. Время обрезки относится к исходному клипу. Скорость от 25 до 400% влияет на высоту звука. Для стоп-кадра задайте от 40 до 60 000 мс. Он показывает первый кадр выбранного диапазона без звука.
4. В разделе **Кадр** выберите **Вписать** для целого изображения с полями или **Заполнить** для кадра без полей. Подстройте масштаб и положение. В разделе **Стиль** задайте цвет, надпись или переход из предыдущего фрагмента. Наплыв и сдвиг сокращают итоговую длительность на время перекрытия.
5. Если хотите убрать разговор, установите громкость общего микса и дорожек с речью в ноль, затем поднимите громкость нужной отдельной дорожки. Сумма общего микса и тех же каналов может дать слишком громкий звук. В MP4 будет один стереомикс.
6. В разделе **Субтитры** задайте интервалы от начала всего проекта. Разрешено до 1000 непересекающихся субтитров. В каждом до трёх строк и 240 символов. Надписи видны в самих кадрах. При сокращении проекта сначала поправьте субтитры, выходящие за новую границу.
7. В **Формате** выберите 16:9, 9:16 или 1:1, короткую сторону 360, 720 или 1080 пикселей и частоту 24, 25, 30, 50 или 60 кадров/с. CPU подходит для программного кодирования. При выборе GPU необходим доступный аппаратный кодировщик H.264. Нажмите **Экспорт MP4**, затем **Открыть результат**. Проверьте звук в самой копии.

Один проект привязан к первому клипу, из которого вы открыли редактор. В нём может быть до 128 фрагментов общей длительностью до суток. Повторно откройте **Монтаж** у того же клипа. Подтверждённые правки сохраняются в локальной базе. Ctrl+Z и Ctrl+Y отменяют и возвращают недавние правки в текущем сеансе. Если последняя сохранённая версия повреждена, Silune попробует открыть предыдущую. Не переносите и не заменяйте исходные файлы во время работы.

Экспорт можно отменить без удаления исходников. Для второго варианта измените формат и экспортируйте заново. Готовые копии хранятся в папке записи и видны в **Клипах**. Начните с короткого ролика, если на диске мало места. Для экспорта нужно место и под временный файл.

### Совместимость и восстановление

Рекомендуется Windows 11 x64 с поддержкой Direct3D 11, Windows Graphics Capture и Media Foundation. Для [аудио приложения](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) нужна сборка Windows от 20348. Используются системные H.264 и AAC, SDR и 48 кГц. Защищённые или свёрнутые окна могут не выдавать кадры. Если GPU не проходит проверку, выберите меньший профиль или CPU. Если запись без звука работает, проверьте выбранное устройство и разрешения Windows на микрофон.

Во время записи создаётся `.mp4.partial`. Нормальное завершение публикует файл с расширением `.mp4` только после записи хвоста. Приложение не заменяет уже существующий ролик. При аварийном завершении сохраните копию исходного partial. В нём могут остаться целые фрагменты. Не удаляйте оригинал до проверки восстановленного видео. Если повреждение случилось до первой ключевой картинки, восстановить видео может быть невозможно.

<a id="en"></a>
## Recording on Windows

Open **Silune** from Start and select **Recording** on the main menu. Starting with 0.8.1, recording, preferences and Lab share one window. The recorder works offline with no device or account.

<p align="center"><img src="../media/studio-en.png" width="832" alt="Home screen with source selection and recording controls"></p>

1. Choose a display or window. A display includes visible notifications. Window capture stops when the selected window closes.
2. Choose a GPU profile and whether to include the pointer. The 720p30 CPU profile is an explicit fallback when hardware encoding fails.
3. Enable audio and microphone only when needed. **Application only** includes child processes. **App and other audio** records other applications separately and excludes the selected process tree from that background track. A single process may own multiple windows. **System audio** includes all sounds on the default output. Application audio requires Windows build 20348 or later.
4. Choose a local folder, then **Start recording**. Minimize to keep recording. Pause and resume exclude the paused interval. Stop and wait for confirmation. The recording status stays visible while capture is active. Switching pages keeps it running.
5. **Silune Lab → Test recording** writes six seconds of synthetic video and audio without accessing the screen, microphone or speakers. The file itself contains audible reference signals.

<a id="mixer-en"></a>

### Source frame, GPU and Clips in 0.8.4

From 0.8.4 the Rust desktop draws the main window with Direct2D and DirectWrite. No browser runtime is required. Updates retain recording settings and local media. Open **Settings** for reduced motion and transparency, or press Ctrl+K for command search.

Choose a source and request one preview frame on the overview. Check the crop and request a new frame if the selection changes. The preview does not save a screenshot or start a recording. Choose a GPU under **Recording → Quality**. **Silune Lab** can run a two-second synthetic video test on the selected adapter. Automatic selection can try another GPU. A specific selection never silently switches adapters or enables software encoding.

<p align="center"><img src="../media/clips-en.png" width="832" alt="Clip search and favourites with sample data"></p>

- Open a recent file on the overview or select it in **Clips**. The player opens muted. Return with **Back** or Escape. Playback depends on the container and available Windows codecs.
- In **Add**, paste a full local file or folder path. Import reads one level of MP4, MOV and M4V video. Network paths and reparse points are excluded. Scan the recording folder, cancel a scan or refresh it later.
- Edit the title, game and comma-separated tags and albums. Combine search with filters. The date uses local file modification time. Use the heart to mark a favourite.
- A folder budget in MiB defaults to zero, which disables it. Applying it or saving a new file can move older unprotected replays to Silune's trash. Favourites are excluded. Trash entries can be restored. They still occupy disk space.
- Deletion from disk needs a separate confirmation for an eligible replay created by Silune. Imported files are protected. A marker sidecar may remain. Check free disk space before starting a new session.
- If the original folder has moved, select the old location in **Add**, locate its replacement and rescan. The app checks for matching clips and protects the relocated files. Before a backup, close Silune. Copy `clips-v1.sqlite3*` from `%LOCALAPPDATA%\Pupue` and the video files.

### App rules, highlights and overlays in 0.8.5

1. In **Recording**, select a window. Set quality, crop, cursor and replay options, then choose **App rules → Use selected window**. Name the rule. **Auto-record** and **Include app audio** are separate opt-ins. The rule remembers the exact local program path and those video choices. Any foreground window from that program may match. Use care with browsers and document editors. Recreate a rule to change its saved video options.
2. While Silune is running, focus a matching window for the configured 1–15 seconds. The rule records just that window. Choose to end on close or after 2–120 seconds away. Returning cancels the countdown. A manual stop suppresses that process until you restart it, restart Silune or select **Allow stopped apps again**. Disable or remove a rule for a lasting change. The manual setup returns afterwards. Rules never inherit microphone, other apps, monitoring or overlays.
3. For automatic clips, enable **Instant replay**. In **Highlights and clips** choose **Save a clip when I add a marker**. The first marker requests a clip ending at that moment. Further markers within three seconds do not trigger extra clips. Same-frame events share one marker. With replay off you get markers only. The header shows elapsed time, a ring for replay-only buffering and two bars for pause.
4. To mark a moment by voice during capture, enter a two-to-six-word phrase and grant temporary microphone access. Wait until local Windows speech recognition is ready. This requires an installed compatible recognizer. The microphone stays out of the mix unless enabled separately. Pause, source change or stop ends voice control.
5. For experimental Counter-Strike 2 highlights, select **Create CS2 integration file**. Supply the game's full `game\csgo\cfg` directory. Silune never replaces an existing `gamestate_integration_silune.cfg`. Keep that file private. Enable **Mark eliminations in CS2**, restart the game and record its window. Only increases in the local player's live round kill count are supported. Voice and game events request clips whenever replay is on. Stop recording and disable the switch to stop listening. Remove just the generated file from the game directory and restart the game to stop its local posts. This integration has been tested with synthetic events. All other games can use manual highlights.
6. For the next manual capture, select a source and open **Recording overlays**. Choose directional keys and mouse buttons for a window, or use **Find cameras** to choose a camera and corner. Apply before starting. Overlays become part of the recording and replays. Only the four arrows and primary mouse buttons are sampled while the window has focus. Pause releases the camera until resume. Changing the source or ending the manual session clears the choices. Losing a camera leaves the base recording running.

<a id="edit-en"></a>
### Video editor in 0.8.6

1. In **Clips**, choose an MP4 and open **Video editor** or use the scissors on its card. Silune Lab can generate a test recording if you want to try the workflow offline.
2. Press Space for a silent, reduced-resolution preview. Step by an output frame with ← and →. **Split** at a cut, remove the extra segment, reorder segments with the arrows below the timeline or **Add a clip**.
3. Under **Adjust**, set the trim range in source time. It includes the start and excludes the end. Speed ranges from 25 to 400% and changes pitch. A 40–60,000 ms freeze holds the first frame of the range in silence.
4. Fit the full image with bars or fill the frame by cropping. Set zoom, horizontal and vertical position, color and title. A fade or slide overlaps the previous segment and shortens the video by the overlap.
5. To keep only game audio, mute the combined mix and all other tracks, then raise the game track. Combining a mix with its own inputs can double the volume. Export produces one stereo mix.
6. Under **Subtitles**, enter project times for up to 1,000 non-overlapping captions of up to three lines and 240 characters each. Text is burned into the video. Shorten any subtitles that would run past a new end before trimming the project.
7. Under **Format**, choose 16:9, 9:16 or 1:1, a short side of 360, 720 or 1080 pixels and 24, 25, 30, 50 or 60 fps. Use CPU for software encoding. GPU needs an available hardware H.264 encoder. Click **Export MP4**. Review the sound in the exported copy.

Reopen the editor on the original starting clip to resume its project. It holds up to 128 segments and 24 hours. Applied changes are saved in the local library. Ctrl+Z and Ctrl+Y undo and redo recent changes in this session. Silune can recover the previous valid revision if the last save is damaged. Keep the source files in place.

Canceling an export leaves your originals intact. Switch the format and export again to create another version. Find finished copies in the recording folder and in **Clips**. Allow room for the temporary output file.

### Set up the mixer

1. Select the game window and choose **Application only**. Enable **Microphone** to include the default input. For a different input, select it separately in the mixer.
2. In **Mixer → Apps and devices**, choose **Voice chat**, pick the chat application and select **Add source**. This includes the entire application audio. Silune cannot separate speakers inside a call.
3. Check **File tracks**. Up to five inputs fit in six AAC tracks with the mix first. System audio already contains applications, so combining it with separate applications is blocked.
4. Click a channel name to change volume (0–400%), delay (0–2000 ms) and mono. Select **Apply**. The speaker button immediately mutes the input on every route.
5. For an editing-only track, turn off **Split automatically**, keep a letter A–E and clear **Mix**. Keep another source in the mix. Reusing the same letter on two manual routes combines them. Automatic tracks take unused slots. A conversation omitted from the mix may still be present in the file. Remove private tracks before sharing.

![Microphone delay and the F7 binding](../media/recording-mixer-en.png)

Set **Push to talk** on a microphone before recording. Use a key that no recording action needs. Release clears queued audio. For monitoring, choose **Apps and devices → Headphones** and enable listening on the microphone. Use low volume and individual applications so the monitor cannot feed back into a system audio track. Losing the device leaves monitoring off.

During capture the timer and session controls stay within reach on other pages. Choose **Recording** to mark a moment or save a clip. Check input levels in the mixer.

![Recording and instant replay](../media/recording-active-en.png)

Standard channel gain, mute, delay and mono survive a restart. Process and device selections, audio permissions, monitoring, microphone keys and manual routes apply only to the current session.

### Instant replay and markers

Select the capture source and audio, then open **Recording → Instant replay**. Enable **Keep recent footage** and select SSD or RAM. Choose a duration from 15 seconds to 20 minutes and optionally enable **Save full session**. Select **Apply**, then **Start buffer** or **Start recording**. The menu shows available time and lets you save a clip or add a marker. Stopping clears unsaved history.

Choose **Ctrl + Alt** or **Ctrl + Shift** under **Shortcuts** to enable **F5** for 15 seconds, **F6** for the selected duration and **F7** for a marker. All shortcuts start disabled. A clip includes every audio track. It starts at the preceding keyframe, so check the actual range under the timer. Early clips use available history. A request on pause may complete after resuming or stopping. Keep the adjacent `.mp4.silune.json` file with your video to preserve relative marker times.

Disk mode shares the session file when possible, otherwise using temporary segments. Allow about 3 GB for 20 minutes at 20 Mbps, plus audio, saved clips and a 512 MiB reserve. Estimates include two seconds of headroom. The optional 96 MiB compressed RAM buffer is separate from application and codec memory. High bitrate peaks can shorten available RAM history. Choose a shorter window, a lower bitrate or SSD for longer clips.

### Regions, displays and shortcuts

After choosing a window or display, select **Capture region**. Enter the left and top offsets, width and height in physical pixels relative to the source. **Entire source** resets the crop. If a smaller window no longer contains your entire crop, recording stops. The camera button saves a native-resolution PNG of the selected area with no audio, before or during a recording.

Pause to switch windows within the same recording. With per-application audio, choose another window in the same process or start a separate recording. Use windowed or borderless mode for games. Exclusive fullscreen support depends on the application. A display capture includes all visible content.

**All displays** combines two to eight screens in their Windows layout. Uncovered gaps stay black. Review the selection after display changes. For a single unrotated display you can explicitly select [DXGI Desktop Duplication](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api). The display driver determines pointer visibility in this mode. Use the standard capture option to control the pointer.

In **Quality**, choose even dimensions, frame rate and bitrate in kbit/s. A value of 20000 means 20 Mbps. Hardware limits vary by encoder. In **Shortcuts**, opt into **Ctrl + Alt** or **Ctrl + Shift** with **F8** to start or stop recording, **F9** to pause or resume and **F10** for a screenshot. Shortcuts stay active while minimized and are released when Silune exits. Choose a different group if another app already uses a key.

The default location is Silune under Videos. Plan for about 9 GB per hour of video at 20 Mbps, plus audio. Every enabled input is recorded as stereo AAC at 48 kHz. With two or more inputs, track one is the playback mix, followed by isolated inputs. In an editor mute the mix when using the individual tracks. Disconnected devices leave silence in their original track. Restart recording to reconnect them. Source and audio selection reset on restart. The folder and quality preset persist separately from device settings.

Use Windows 11 x64 with Direct3D 11, Windows Graphics Capture and Media Foundation. The current profiles use SDR H.264. Protected and minimized windows may stop delivering frames. A recording in progress has a `.mp4.partial` suffix. After a crash, keep the original and attempt recovery from a copy. Fragments completed before an interruption can survive. An interruption before the first keyframe can leave nothing recoverable.
