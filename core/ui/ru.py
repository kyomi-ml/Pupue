"""Russian terminal vocabulary. Raw reports, logs on disk and protocol values stay stable."""

import re
from functools import lru_cache

from .. import codec


_TITLES = {
    "Monitor": "Мониторинг", "Diagnostics": "Диагностика", "Mouse observation": "Проверка мыши",
    "Compare reports": "Сравнение отчётов", "Gate [G]": "Кнопка [G]", "Gate": "Кнопка",
    "Session": "Сеанс", "Controller": "Плата", "Capture": "Захват", "Frames": "Счётчик",
    "Trigger": "Триггер", "Last frame": "Кадр",
    "Error": "Ошибка", "Board": "Плата", "Profile": "Профиль", "Report": "Отчёт",
    "Latency": "Задержка", "Screen capture": "Захват экрана", "Colour detection": "Проверка цвета",
    "Click path": "Путь клика", "Measured path": "Измеренный путь",
    "USB status RTT": "Ответ USB",
    "Frame interval": "Интервал кадров", "USB poll delay": "Задержка USB", "Elapsed": "Время работы",
    "USB quality": "Качество USB", "USB recovery": "Возврат связи", "Host errors": "Ошибки USB Host",
    "Host mouse": "Мышь USB Host", "Mouse format": "Формат мыши", "Host polling": "Опрос USB Host",
    "Stack sample": "Стек платы",
    "Frame health": "Пропуски кадров",
    "Board resources": "Ресурсы платы", "Last board reply": "Ответ платы", "Last mouse report": "Данные мыши",
    "Connection": "Подключение", "Board firmware": "Прошивка", "USB protocol": "Протокол USB",
    "Mouse poll set": "Опрос мыши", "Capture poll set": "Опрос экрана", "Last reset": "Перезапуск",
    "Board settings": "Настройки платы", "Comparison": "Сравнение", "Run conditions": "Условия теста",
    "Mode": "Режим", "Status": "Состояние", "Board link": "Связь с платой", "Reports": "Отчёты мыши",
    "Dropped": "Отфильтровано", "Details": "Подробности", "Click timing": "Время кликов", "Buttons held": "Нажаты",
    "Stale button mask": "Прошлые нажатия", "Buttons seen": "С запуска платы", "Wheel": "Колесо", "Input": "Ввод",
    "Press and release": "Нажать и отпустить", "Button cycles": "В этом замере", "Initial release": "Первое отпускание",
    "Long hold": "Удержание", "Last release check": "Отпускание", "Live button check": "Проверка кнопок",
    "Steps passed": "Пройдено", "Physical test": "Проверка мыши", "Test note": "Примечание",
    "Instructions": "Инструкция", "Quick pairs": "Быстрые пары", "Release check": "Отпускание",
    "Ambiguous packets": "Спорные пакеты", "Direct USB": "Прямой USB", "Long holds": "Удержания",
    "Physical mouse test": "Проверка мыши", "Direct USB button test": "Проверка кнопок по USB",
}

_COMMANDS = {
    "Pause": "Пауза", "Resume": "Продолжить", "Back": "Назад", "Diagnostics": "Диагностика",
    "Stop colour check": "Выкл. триггер", "Start colour check": "Вкл. триггер",
    "Change gate": "Сменить кнопку",
    "Firmware wizard": "Прошивка", "Disarm controller": "Отключить плату", "Arm controller": "Включить плату",
    "Save report": "Сохранить отчёт", "Compare last two": "Сравнить отчёты", "Observe mouse": "Проверить мышь",
    "Skip step": "Пропустить шаг", "Restart steps": "Начать заново",
}

_VALUES = {
    "Starting": "Запуск", "Startup failed": "Ошибка запуска", "Stopped": "Остановлен",
    "Armed": "Активен", "Disarmed": "Отключён", "Monitoring": "Наблюдение",
    "Paused": "Пауза", "Dry-run (view only)": "Тест · только захват", "Dry-run": "Тест · только захват",
    "controller disarmed": "плата отключена", "Not connected": "Нет связи", "Offline by request": "Тест без платы",
    "Connected": "Подключена", "Disconnected": "Связь потеряна", "Reconnecting": "Повторное подключение",
    "Verification failed": "Проверка не пройдена", "Unstable": "Связь нестабильна",
    "Verifying": "Проверка", "Controller unavailable": "Плата недоступна", "No sample yet": "Нет измерений",
    "Capture-only after verification failed": "Проверка не пройдена · доступен только захват",
    "Closed": "Завершён", "Screen": "Экран", "toggle": "клавишей", "pause": "пауза",
    "board disconnected": "нет связи с платой", "board state write failed": "ошибка отправки",
    "resume failed": "не удалось возобновить", "unknown": "неизвестен", "None": "нет",
    "Settings applied.": "Настройки применены.", "Gate edit canceled.": "Смена кнопки отменена.",
    "Display layout changed": "Изменилась конфигурация экранов",
    "Windows resumed from sleep": "Windows вышла из сна",
    "STOP confirmed": "остановка подтверждена", "STOP unconfirmed": "нет подтверждения остановки",
    "mouse disconnected": "мышь отключена", "USB Host unavailable": "USB Host недоступен",
    "board disarmed": "плата отключена", "board status timeout": "плата не отвечает",
    "previous session was disarmed": "контроллер был отключён", "mouse observation": "проверка мыши",
    "Reopening display": "Переподключение экрана", "Capture or detector error": "Ошибка захвата или анализа",
    "Not started": "Ожидание запуска", "Released": "Завершён", "Waiting for a frame": "Ожидание кадра",
    "Colour found": "Цвет найден", "No match": "Цвет не найден", "none": "не требуется",
    "always enabled": "без удержания", "mss": "MSS", "dxgi": "DXGI",
    "on": "включён", "off — press T": "выключен · [T] включить",
    "idle": "ожидание", "measuring": "измерение", "[P] cancels": "[P] отменить",
    "switching to the game in a moment": "ожидание переключения в игру", "Loaded": "Загружен",
    "Fallback": "Резервный", "Restricted": "Ограниченный", "Capture only": "Только захват",
    "Waiting for samples": "Сбор данных", "Could not save report": "Не удалось сохранить отчёт",
    "No stage has measurements": "В отчётах нет измерений", "Missing in one report": "Нет в одном из отчётов",
    "Connection modes differ or are incomplete.": "Разные типы подключения или недостаточно данных",
    "Configured rate was not recorded for both runs.": "Частота опроса указана не в обоих отчётах",
    "Values differ": "Значения отличаются", "Only status requests": "Чтение состояния",
    "Save at least two reports with [R]": "Сохраните не менее двух отчётов клавишей [R]",
    "Few samples": "Мало данных", "Typical slower": "Медиана выросла", "Tail slower": "p95 вырос",
    "Improved": "Быстрее", "Stable": "Без изменений",
    "USB Host Shield interval": "интервал USB Host Shield",
    "Board link confirmed; Host status requires newer telemetry": "Связь есть · обновите прошивку для статуса USB Host",
    "USB Host Shield initialization failed": "Сбой запуска USB Host Shield",
    "USB Host Shield is ready; USB bus is not running": "USB Host Shield готов · шина неактивна",
    "USB Host bus is active; a mouse is not ready": "Шина USB активна · мышь не готова",
    "USB Host Shield and physical mouse are connected": "USB Host Shield и мышь подключены",
    "controller stop could not be verified before arming": "Плата не подтвердила остановку перед запуском",
    "controller firmware fingerprint does not match this profile": "Отпечаток прошивки отличается от указанного в профиле",
    "automatic input is disabled in this session": "автоматический ввод отключён",
    "Waiting for board data": "Ожидание ответа платы", "Status replies stopped": "Плата перестала отвечать",
    "Update board firmware for button and wheel telemetry": "Обновите прошивку для проверки кнопок и колеса",
    "Use the direct USB button test for Windows event intervals": "Для замера интервалов подключите мышь напрямую",
    "Waiting for a fresh physical report": "Ожидание данных мыши", "Board snapshots can miss clicks": "Плата может пропускать клики",
    "use the direct USB button test": "проверьте мышь по USB напрямую", "Complete": "Завершено",
    "Incomplete": "Проверено не всё", "All five observed": "Все пять кнопок нажаты и отпущены",
    "press not observed": "нажатие не попало в замер",
    "release the button to check": "отпустите кнопку для проверки", "ready": "готов", "not ready": "не готов",
    "mouse connected": "мышь подключена", "mouse absent": "мышь отсутствует",
    "Previous EEPROM format": "Старый формат EEPROM", "Unavailable through the bootloader": "Загрузчик не передал данные",
    "Power-on": "Подача питания", "External reset": "Внешний сброс", "Brownout": "Просадка питания",
    "gate held": "удержание", "gate released": "отпущено", "No data": "Нет данных",
    "armed": "Контроллер включён", "paused": "Пауза", "resumed": "Работа продолжена",
    "monitoring resumed; controller disarmed": "Наблюдение возобновлено · плата отключена",
    "colour trigger off": "Проверка цвета выключена",
    "colour trigger on": "Проверка цвета включена",
    "simple trigger: dry-run, screen capture only": "Тестовый режим · только захват экрана",
    "Monitoring resumed. Release the gate to re-arm.": "Наблюдение продолжено · отпустите кнопку удержания",
    "board stop confirmed": "Плата подтвердила остановку", "board stop unconfirmed": "Нет подтверждения остановки платы",
    "board reconnected; trigger remains disarmed": "Связь восстановлена · контроллер отключён",
    "Gate held. The controller stays disarmed.": "Кнопка удерживается · контроллер отключён",
    "Gate status unavailable. The controller stays disarmed.": "Нет данных о кнопке · контроллер отключён",
    "Capture returned no frames for 500 ms": "За 500 мс захват не получил ни одного кадра",
    "Profile could not be verified. Capture-only mode is active.":
        "Не удалось проверить профиль · доступен только захват",
    "Restored protected profile from a verified local copy. Restart to load the restored settings.":
        "Профиль восстановлен из резервной копии · перезапустите программу",
    "board_trigger is false; the simple path needs the board-side trigger (set board_trigger=true or use pupue.py)":
        "В профиле выключено управление триггером через плату",
    "the board did not confirm the trigger policy (reflash firmware v6?)":
        "Плата не подтвердила параметры триггера · проверьте версию прошивки",
    "Safe boot · physical mouse only. After 20 stable seconds restart the board.":
        "Работает только мышь · через 20 с стабильной работы перезапустите плату",
    "board did not confirm stop after reconnect": "После переподключения плата не подтвердила остановку",
    "Held in last fresh report": "Кнопка была нажата", "move mouse to verify release": "двигайте мышью для проверки",
    "Wheel up": "Колесо вверх", "Wheel down": "Колесо вниз", "Scroll one step": "Прокрутите на один шаг",
    "Release, then press and hold until confirmed": "Отпустите, затем удерживайте до подтверждения",
    "The latest wheel report has the opposite direction.": "Прокрутите колесо в другую сторону",
    "The board wheel counter is full. This step cannot be verified in this session.":
        "Счётчик колеса заполнен · проверка недоступна до перезапуска платы",
    "Release all buttons first, then press one at a time.": "Отпустите все кнопки и нажимайте их по одной",
    "verify one deliberate press": "проверьте одиночное нажатие",
    "release not seen before an interruption": "Отпускание до прерывания не зарегистрировано",
    "release not seen before board status replies stopped": "Плата перестала отвечать до отпускания",
    "release not seen before USB connection changed": "Соединение USB изменилось до отпускания",
    "release not seen before mouse disconnected": "Мышь отключена до отпускания",
    "release not seen before board status resumed after a gap": "Не удалось проверить отпускание после паузы связи",
    "release not seen before button telemetry became unavailable": "Данные кнопок недоступны до отпускания",
}

_PARTS = {
    " replies": " ответов", " late": " с задержкой", " timeouts": " тайм-аутов", " attempts": " попыток",
    " missed in a row": " пропущено подряд", " I/O errors": " ошибок ввода", " malformed reports": " сбоев формата",
    " stalls": " зависаний", " reopens": " перезапусков", " + wheel": " + колесо",
    " (configured)": " в настройках", " protocol ": " протокол ", "protocol ": "протокол ", "FW ": "прошивка ",
    "selected ": "выбрано ", " s ago": " с назад", "Static RAM": "Статическая ОЗУ", "Min free RAM": "Мин. свободно ОЗУ",
    "observed maximum": "максимум по замерам",
    "capture unavailable: ": "Захват недоступен · ", "detector unavailable: ": "Анализ недоступен · ",
    "capture failed: ": "Ошибка захвата · ", "detect failed: ": "Ошибка анализа · ",
    "board not found": "Плата не найдена", "handshake failed: ": "Ошибка соединения · ",
    "no PONG from the board": "нет ответа платы", "board firmware v": "Прошивка v",
    ", this client needs v": ", требуется v", " (reflash firmware/)": " · обновите прошивку",
    "Settings applied.": "Настройки применены.",
    "Gate edit canceled.": "Смена кнопки отменена.", " The session remains paused.": " Пауза сохранена.",
    " Monitoring resumed. The controller stays disarmed.": " Наблюдение продолжено · плата отключена.",
    "Windows resumed from sleep": "Windows вышла из сна", "Display layout changed": "Изменились экраны",
    ". Reopening capture.": " · перезапуск захвата", "board disconnected": "нет связи с платой",
    "mouse disconnected": "нет связи с мышью", "board status timeout": "плата не отвечает",
    "firmware v": "прошивка v", "display ": "экран ", " fps": " FPS", " captured": " проверено",
    " frames": " кадров", " errors": " ошибок", " moves": " движений", " det": " объектов",
    " ms": " мс", " Hz": " Гц", " ago": " назад", " drops": " отфильтровано", " locked": " заблокировано",
    "losses ": "потери ", "Slot ": "Слот ", "generation ": "версия ", "frame age ": "возраст кадра ",
    "Saved ": "Сохранён ", " during this check": " за проверку", " from board": " на плате",
    "size ": "размер ", " bytes": " байт", "last ": "последнее ", " events since boot": " событий с запуска",
    "board stop confirmed": "остановка подтверждена", "board stop unconfirmed": "остановка не подтверждена",
    "Same button pressed twice within ": "Два нажатия за ",
    "Hold warning begins after ": "Предупреждение после ", "last quick ": "последняя пара ",
    "last interval ": "последний интервал ", "held ": "удержание ", " presses": " нажатий",
    " quick pairs": " быстрых пар", " repeats without release": " повторов без отпускания",
    " releases without press": " отпусканий без нажатия",
    "set_timing failed: ": "Сбой настройки времени · ", "set_gate failed: ": "Сбой настройки кнопки · ",
    "trigger_state failed: ": "Ошибка отправки состояния · ", "noise send failed: ": "Ошибка фонового пакета · ",
    "set_frame_policy failed: ": "Сбой настройки формата · ",
    "Screen capture recovery failed (": "Не удалось восстановить захват (",
    "Report saved to ": "Отчёт сохранён · ",
    " simultaneous down and up markers omitted": " неоднозначных событий пропущено",
}
_TOKENS = re.compile("|".join(map(re.escape, sorted(_PARTS, key=len, reverse=True))))
_MOUSE = ("ЛКМ", "ПКМ", "Колесо", "М4 · назад", "М5 · вперёд")
_KEYS = dict(lalt="Левый Alt", ralt="Правый Alt", alt="Alt", lctrl="Левый Ctrl", rctrl="Правый Ctrl",
             ctrl="Ctrl", lshift="Левый Shift", rshift="Правый Shift", shift="Shift")
_START = re.compile(r"simple trigger: gate=\S+ mode=(edge|hold) board_click=(on|off) noise=(on|off) ttl=([0-9]{1,5})ms")
_COLOUR = re.compile(r"colour (present|gone) \(ratio ([01])\.([0-9]{2})\)")
_STOP = re.compile(r"stopped: frames=([0-9]+) noise=([0-9]+) errors=([0-9]+)")
_ERRORS = re.compile(r"([0-9]+) errors")
_MOUSE_LIST = re.compile(r"(?:Left|Right|Middle|Back|Forward)(?:, (?:Left|Right|Middle|Back|Forward))*")
_MOUSE_HELD = re.compile(r"\b(Left|Right|Middle|Back|Forward) ([0-9]+\.[0-9]) s\b")


@lru_cache(maxsize=128)
def button(text, compact=False):
    """Translate a known binding without substituting a default for an unknown one."""
    kind, key = codec.gate_kind(text, default=("unknown", None))
    if kind == "mouse":
        name = _MOUSE[key]
        return name.partition(" · ")[0] if compact else name
    if kind == "key":
        return _KEYS[key]
    if kind == "none":
        return "не требуется"
    return text.upper() if re.fullmatch(r"f[0-9]{1,2}", text) else text


def _errors(count):
    last = int(count[-2:])
    plural = "ошибок"
    if not 11 <= last <= 14:
        if last % 10 == 1:
            plural = "ошибка"
        elif 2 <= last % 10 <= 4:
            plural = "ошибки"
    return f"{count} {plural}"


@lru_cache(maxsize=256)
def title(text):
    if text.startswith("Step "):
        return "Шаг " + text[5:]
    if _MOUSE_LIST.fullmatch(text):
        return button(text, compact=True)
    return _TITLES.get(text, text)


@lru_cache(maxsize=128)
def shortcut(text):
    key, space, action = text.partition(" ")
    return key + space + _COMMANDS.get(action, action)


@lru_cache(maxsize=512)
def value(text):
    if text in _VALUES:
        return _VALUES[text]
    if text in codec.GATE_BUTTONS or text in codec.KEY_GATES:
        return button(text)
    if match := _START.fullmatch(text):
        mode, armed, noise, ttl = match.groups()
        mode = "Удержание" if mode == "hold" else "Одиночное нажатие"
        state = "включён" if armed == "on" else "выключен"
        packets = "вкл." if noise == "on" else "выкл."
        return f"{mode} · триггер {state} · сигнал до {ttl} мс · фоновые пакеты {packets}"
    if text.startswith("hold ") and text.endswith(" to trigger"):
        key = text[len("hold "):-len(" to trigger")]
        if key == "none":
            return "Кнопку удерживать не нужно"
        return f"Для активации удерживайте {button(key, compact=True)}"
    if match := _COLOUR.fullmatch(text):
        if match[1] == "gone":
            return "Цвет не найден"
        percent = int(match[2]) * 100 + int(match[3])
        return f"Цвет найден · совпало {percent or '<1'} % пикселей"
    if match := _STOP.fullmatch(text):
        return f"Сеанс завершён · проверено {match[1]} · фоновых пакетов {match[2]} · {_errors(match[3])}"
    if match := _ERRORS.fullmatch(text):
        return _errors(match[1])
    if text.startswith("Gate set to "):
        key, _, rest = text[len("Gate set to "):].partition(".")
        return "Выбрана кнопка " + button(key) + "." + value(rest)
    if text.startswith("error: "):
        return "Ошибка · " + value(text[7:])
    if text.startswith("Config: "):
        return "Профиль · " + value(text[8:])
    if text.startswith("disarmed (") and ")" in text:
        reason, _, state = text[10:].partition(")")
        details = f" · {value(state[2:])}" if state.startswith("; ") else value(state)
        return f"Контроллер отключён ({value(reason)})" + details
    if " · " in text:
        return " · ".join(value(piece) for piece in text.split(" · "))
    if _MOUSE_LIST.fullmatch(text):
        return ", ".join(button(part, compact=True) for part in text.split(", "))
    if text.endswith(" button") and _MOUSE_LIST.fullmatch(text[:-7]):
        return button(text[:-7])
    if text.endswith(" s"):
        if text.startswith(("held ", "Hold warning begins after ")):
            text = text[:-2] + " с"
        else:
            return _MOUSE_HELD.sub(lambda item: f"{button(item[1], compact=True)} {item[2]} с", text)
    if text.endswith("/s") and text[:-2].isdecimal():
        return text[:-2] + "/с"
    return _TOKENS.sub(lambda match: _PARTS[match[0]], text)
