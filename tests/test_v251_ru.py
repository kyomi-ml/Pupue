"""Russian panel text and first-run messages, rendered entirely in memory."""

import io
from unittest.mock import Mock

from core.terminal_panel import TerminalPanel
from core.ui import ru


def run(h):
    h.section("Terminal: Russian dashboard and startup journal")
    panel = TerminalPanel(io.StringIO(), Mock(), Mock(), animate=False)
    messages = (
        "simple trigger: gate=xbutton2 mode=hold board_click=on noise=on ttl=300ms",
        "hold xbutton2 to trigger",
        "colour gone (ratio 0.00)",
    )
    try:
        for message in messages:
            panel.write_log(message)
        journal = [text for _, _, text, _ in panel._lines]
        h.eq("separate settings, activation hint and first sample", journal, [
            "Удержание · триггер включён · сигнал до 300 мс · фоновые пакеты вкл.",
            "Для активации удерживайте М5",
            "Цвет не найден",
        ])
        h.truthy("new startup lines fit an 86-column log", all(len(text) <= 68 for text in journal))
        panel.write_log("\x1b[31mhold xbutton1 to trigger\x1b[0m")
        h.eq("strip escapes before matching", panel._lines[-1][2], "Для активации удерживайте М4")
    finally:
        panel.close()
    h.eq("edge/off startup is distinct",
         ru.value("simple trigger: gate=none mode=edge board_click=off noise=off ttl=400ms"),
         "Одиночное нажатие · триггер выключен · сигнал до 400 мс · фоновые пакеты выкл.")
    h.eq("no request to hold a missing button", ru.value("hold none to trigger"), "Кнопку удерживать не нужно")
    h.eq("button alias is compact when requested", ru.button("0x06", compact=True), "М5")
    h.eq("numeric aliases resolve to the right mouse button", ru.button("5"), "М4 · назад")
    h.eq("side button name", ru.value("xbutton2"), "М5 · вперёд")
    h.eq("mouse wheel as button", ru.button("middle"), "Колесо")
    h.eq("modifier alias", ru.button("0xa4"), "Левый Alt")
    h.eq("function keys in settings", ru.button("f11"), "F11")
    h.eq("unknown key never displays a default button", ru.button("custom"), "custom")
    h.eq("translated button list", ru.value("Left, Right, Middle, Back, Forward"), "ЛКМ, ПКМ, Колесо, М4, М5")
    h.eq("translated status", ru.value("Connected · FW 6 · protocol 5"), "Подключена · прошивка 6 · протокол 5")
    h.eq("capture row", ru.value("mss · display 1 · 5×5 · 60 fps"), "MSS · экран 1 · 5×5 · 60 FPS")
    h.eq("no match is unambiguous", ru.value("No match"), "Цвет не найден")
    h.eq("rounded nonzero pixel ratio", ru.value("colour present (ratio 0.00)"), "Цвет найден · совпало <1 % пикселей")
    h.eq("percent in journal", ru.value("colour present (ratio 0.16)"), "Цвет найден · совпало 16 % пикселей")
    h.eq("separate gate change and paused state", ru.value("Gate set to right. The session remains paused."),
         "Выбрана кнопка ПКМ. Пауза сохранена.")
    h.eq("unmatched logs remain intact", ru.value("UnspecifiedDevice(0x01)"), "UnspecifiedDevice(0x01)")
    h.eq("config warnings translated as complete phrases",
         ru.value("Config: Profile could not be verified. Capture-only mode is active."),
         "Профиль · Не удалось проверить профиль · доступен только захват")
    h.eq("emergency mode translated before splitting the middle dot",
         ru.value("error: Safe boot · physical mouse only. After 20 stable seconds restart the board."),
         "Ошибка · Работает только мышь · через 20 с стабильной работы перезапустите плату")
    h.eq("mouse hold timer", ru.value("Right 6.5 s, Back 5.2 s"), "ПКМ 6.5 с, М4 5.2 с")
    h.eq("step header and command", (ru.title("Step 3"), ru.shortcut("[S] Skip step")),
         ("Шаг 3", "[S] Пропустить шаг"))
    h.eq("status report units", ru.value("287/s · size 8 bytes"), "287/с · размер 8 байт")
    for count, suffix in ((0, "ошибок"), (1, "ошибка"), (2, "ошибки"), (5, "ошибок"), (11, "ошибок"),
                          (14, "ошибок"), (21, "ошибка"), (22, "ошибки"), (111, "ошибок"), (124, "ошибки")):
        h.eq(f"Russian error count {count}", ru.value(f"8630 captured · {count} errors"),
             f"8630 проверено · {count} {suffix}")
