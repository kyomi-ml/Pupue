"""Non-blocking settings and preset screens inside the main terminal."""

from .. import config, profile_history, profiles
from ..profiles import transfer
from . import ru


_SETTINGS_FIELDS = {key: label for key, label in profiles.FIELDS.items()
                    if key not in ("zone", "zone_width", "zone_height")}
# Trigger-critical values live outside presets (they are not portable), but the
# console editor must expose them: otherwise the only way to change the colour
# rule or the board timing is a hand-edited config.json.
_EXTRA_FIELDS = {
    "color": "Цвет метки",
    "zone": "Радиус зоны",
    "color_tolerance": "Допуск цвета",
    "zone_width": "Ширина зоны",
    "zone_height": "Высота зоны",
    "delay_min_ms": "Задержка от, мс",
    "delay_max_ms": "Задержка до, мс",
    "hold_min_ms": "Удержание от, мс",
    "hold_max_ms": "Удержание до, мс",
    "hold_click_interval_ms": "Темп серии, мс",
    "interval_jitter_ms": "Разброс серии, мс",
    "max_clicks_per_sec": "Предел кликов/с",
}
_SETTINGS_FIELDS.update(_EXTRA_FIELDS)

_FUNCTIONS = tuple(f"f{i}" for i in range(1, 13))
_MOUSE = ("xbutton2", "xbutton1", "middle", "right", "left")
_MODIFIERS = ("lalt", "ralt", "lctrl", "rctrl", "lshift", "rshift")
_BINDINGS = ("gate_button", "toggle_key")
_COLORS = ("", "#33E5D3", "#6BB9FF", "#B992FF", "#FF9FC6", "#FFAD7B", "#FFE47D", "#97ED83", "#FFFFFF")
_CHOICES = {
    "gate_button": _MOUSE + _MODIFIERS,
    "toggle_key": ("",) + _FUNCTIONS,
    "ui_shimmer": (True, False),
    "ui_compact": (True, False),
    "ui_mini": (True, False), "ui_resources": (True, False), "ui_eco": (True, False),
    **{key: values for key, values in config.ENUMS.items() if key.startswith("ui_")},
    "ui_intro": (True, False),
    "ui_color": _COLORS,
    "capture_fps": config.CAPTURE_RATES,
}
_LABELS = {
    "aqua": "Бирюза", "ice": "Лёд", "mint": "Мята", "violet": "Сирень", "mono": "Графит", "silver": "Серебро",
    "slow": "Медленно", "normal": "Обычно", "fast": "Быстро",
    "status": "Удержание", "capture": "Захват", "controller": "Контроллер",
    "off": "Выкл", "soft": "Мягко", "bright": "Ярко", "strong": "Заметно",
    "narrow": "Узкие", "wide": "Широкие", "air": "Свободно", "tight": "Плотно",
}
_DESCRIPTIONS = {
    "ui_compact": "Сокращённая панель без журнала и графика",
    "ui_shimmer": "Переливы, проявление текста и прокрутка цифр",
    "ui_mini": "Минимум строк. Клавиша K возвращает полную панель",
    "ui_eco": "Снижает частоту отрисовки и отключает анимацию в фоне",
    "ui_resources": "Нагрузка ПК и датчики Windows в полном и кратком виде",
    "ui_theme": "Смена палитры сбрасывает свой цвет",
    "ui_speed": "Скорость переливания текста при включённой анимации",
    "ui_order": "Какая строка будет закреплена вверху панели",
    "ui_color": "Стрелки для готового цвета · C для точного значения RGB",
    "ui_glow": "Яркость свечения цветных полос",
    "ui_stripe_width": "Ширина чередующихся белых и цветных полос",
    "ui_motion": "Интенсивность шлейфа при смене символов",
    "ui_density": "Плотность строк в панели терминала",
    "ui_intro": "Анимация появления текста при запуске",
    "capture_fps": f"Верхняя граница частоты захвата · по умолчанию {config.DEFAULT_CAPTURE_FPS} FPS",
    "monitor": "Номер экрана для захвата. Основной экран — 1",
    "gate_button": "Кнопка удержания. Для быстрого выбора нажмите G на главном экране",
    "toggle_key": "Глобальная клавиша включения и отключения контроллера",
    "zone_offset_x": "Сдвиг от центра вправо (+) или влево (−), пиксели",
    "zone_offset_y": "Сдвиг от центра вниз (+) или вверх (−), пиксели",
    "color": "Цвет метки, которую ловит программа · C для точного значения, T для цвета из зоны",
    "zone": "Половина стороны квадратной зоны в пикселях. 0 заменяет точная ширина и высота",
    "color_tolerance": "Допуск по каждому каналу. 0 = только точное совпадение",
    "zone_width": "Ширина области проверки в пикселях. 0 = авто, две стороны зоны",
    "zone_height": "Высота области проверки в пикселях. 0 = авто, две стороны зоны",
    "delay_min_ms": "Нижняя граница случайной задержки перед нажатием",
    "delay_max_ms": "Верхняя граница случайной задержки перед нажатием",
    "hold_min_ms": "Минимальная длина удержания ЛКМ",
    "hold_max_ms": "Максимальная длина удержания ЛКМ",
    "hold_click_interval_ms": "Интервал повторов при удержании: 103 мс Vandal, 91 Phantom, 75 Spectre, 154 Guardian",
    "interval_jitter_ms": "Случайный разброс интервала. 0 = ровный темп оружия",
    "max_clicks_per_sec": "Предел нажатий. Плата выдаёт не больше 40 в секунду; 0 снимает предел",
}
_TITLE = {"settings": "Настройки", "profiles": "Профили", "history": "История",
          "review": "Проверка изменений", "name": "Новый профиль",
          "color": "Цвет текста", "bind": "Назначение кнопок", "export": "Экспорт настроек",
          "delete": "Удаление профиля", "overwrite": "Обновление профиля"}
_ALIAS = {"ы": "s", "р": "h", "г": "u", "л": "k", "т": "n", "ч": "x", "ц": "w",
          "и": "b", "у": "e", "ш": "i", "а": "f", "м": "v", "с": "c"}
_HEX_ALIAS = str.maketrans("фисвуа", "abcdef")
_ENTER = ("\r", "\n")
_ERASE = ("\b", "\x7f")
_BACK = "[Esc] Назад"
_SELECT = "[↑↓] Выбор"


# Settings that can take effect in the running session without a restart.
# Board timing/policy goes through a fresh send, colour through the detector,
# zone geometry and monitor through a capture reopen, appearance through the
# live panel configuration. Only key bindings change the hotkey listeners.
LIVE_FIELDS = frozenset({
    "capture_fps", "color", "color_tolerance", "monitor",
    "zone", "zone_width", "zone_height", "zone_offset_x", "zone_offset_y",
    "delay_min_ms", "delay_max_ms", "hold_min_ms", "hold_max_ms",
    "max_clicks_per_sec", "hold_click_interval_ms", "interval_jitter_ms",
    "click_pause_chance", "trigger_mode", "trigger_ttl_ms",
    *[name for name in config.DEFAULTS if name.startswith("ui_")],
})
_LIVE_BOARD_FIELDS = frozenset({
    "delay_min_ms", "delay_max_ms", "hold_min_ms", "hold_max_ms",
    "max_clicks_per_sec", "hold_click_interval_ms", "interval_jitter_ms",
    "click_pause_chance", "trigger_mode", "trigger_ttl_ms",
})
_LIVE_DETECTOR_FIELDS = frozenset({"color", "color_tolerance"})
_LIVE_ZONE_FIELDS = frozenset({"zone", "zone_width", "zone_height",
                               "zone_offset_x", "zone_offset_y", "monitor"})


def requires_reload(changes):
    """True only for edits that change console key listeners.

    ``profile_name`` is bookkeeping written with the selected preset, not a
    runtime setting, so naming or switching a preset does not restart by
    itself; an actual key-listener change in the same edit still does.
    """
    return any(field != "profile_name" and
               (field in ("gate_button", "toggle_key")
                or (not field.startswith("ui_") and field not in LIVE_FIELDS))
               for field in changes)


def _hex_rgb(value):
    """[r, g, b] -> "#RRGGBB" (never raises)."""
    try:
        r, g, b = (max(0, min(255, int(channel))) for channel in value)
    except (TypeError, ValueError):
        return "#FFFFFF"
    return f"#{r:02X}{g:02X}{b:02X}"


def _rgb_from_hex(text):
    """Six hex digits -> [r, g, b], or None when the text is incomplete."""
    text = str(text).strip().lstrip("#")
    if len(text) != 6:
        return None
    try:
        return [int(text[0:2], 16), int(text[2:4], 16), int(text[4:6], 16)]
    except ValueError:
        return None


def _show(key, value):
    if key == "ui_color":
        return value or "Из палитры"
    if key == "color":
        return _hex_rgb(value) if value else "—"
    if key == "capture_fps":
        return f"{value} FPS"
    if key == "max_clicks_per_sec":
        return "без предела" if value == 0 else f"{value} / с"
    if key.startswith("ui_") and key in config.ENUMS:
        return _LABELS.get(value, value)
    if type(value) is bool:
        return "вкл" if value else "выкл"
    if key in ("zone_width", "zone_height") and value == 0:
        return "авто"
    if not value and isinstance(value, str):
        return "—"
    if key in _BINDINGS:
        if key != "gate_button" and len(value) == 1:
            return value.upper()
        return ru.button(value)
    return str(value)


def _step(field, value, direction):
    if field == "color":
        palette = [entry for entry in _COLORS if entry]
        current = _hex_rgb(value) if value else ""
        index = palette.index(current) if current in palette else (0 if direction > 0 else -1)
        nxt = palette[(index + direction) % len(palette)]
        return [int(nxt[1:3], 16), int(nxt[3:5], 16), int(nxt[5:7], 16)]
    if field in _CHOICES:
        choices = _CHOICES[field]
        if value not in choices:
            return choices[0 if direction > 0 else -1]
        return choices[(choices.index(value) + direction) % len(choices)]
    lo, hi = config.RANGES[field]
    step = 8 if field in ("zone_width", "zone_height") else 1
    return min(hi, max(lo, value + direction * step))


class Editor:
    """Keep edits in memory until a diff has been reviewed and accepted."""

    def __init__(self, cfg, page):
        self.cfg = cfg
        self.original = {**profiles.snapshot(cfg.data),
                         "profile_name": cfg.get("profile_name", ""),
                         **{key: cfg.data.get(key, config.DEFAULTS[key])
                            for key in _EXTRA_FIELDS}}
        self.draft = dict(self.original)
        self.page = page
        self.error = ""
        self.index = 0
        self.items = {}
        self.selected = ""
        self.history = []
        self.previous = page
        self.name = ""
        self.changes = {}
        self.notice = ""
        self.paused = False
        self.bind_ready = False
        self.color = ""
        self.color_field = "ui_color"
        self.saved_color = ""
        self.imported = None
        self.export = None
        self.destination = None
        if page == "profiles":
            try:
                self.items = profiles.presets(cfg.path)
            except (OSError, ValueError, RecursionError):
                self.error = "Список профилей недоступен. Проверьте файл профилей"

    def _conflicts(self):
        return profiles.binding_conflicts({**self.cfg.data, **self.draft})

    def _field(self):
        return tuple(_SETTINGS_FIELDS)[self.index]

    def _jump(self, field):
        self.index = tuple(_SETTINGS_FIELDS).index(field)

    def _set_binding(self, button):
        field = self._field()
        if button not in _CHOICES[field]:
            self.error = "Эту кнопку нельзя назначить на выбранное действие"
            return
        proposed = {**self.draft, field: button}
        issues = profiles.binding_conflicts({**self.cfg.data, **proposed})
        if issues:
            self.error = issues[0]
            return
        self.draft = proposed
        self.page = "settings"
        self.notice = f"{profiles.FIELDS[field]} · {_show(field, button)} · Enter для проверки"

    def poll_bind(self, is_down):
        """Sample allowed buttons only while the focused editor requests a binding."""
        if self.page != "bind" or not self.paused or self._field() == "toggle_key":
            self.bind_ready = False
            return False
        buttons = [name for name in _MOUSE + _MODIFIERS if is_down(name)]
        if not buttons:
            self.bind_ready = True
            return False
        if not self.bind_ready:
            return False
        self.bind_ready = False
        self.error = ""
        if len(buttons) > 1:
            self.error = "Отпустите кнопки и нажмите только одну"
        else:
            name = buttons[0]
            self._set_binding(name)
        return True

    def _bind(self, key):
        field = self._field()
        if key in ("[", "]"):
            index = _BINDINGS.index(field) + (1 if key == "]" else -1)
            self._jump(_BINDINGS[index % len(_BINDINGS)])
            self.bind_ready = False
        elif not self.paused:
            self.error = "Сначала поставьте сеанс на паузу клавишей P"
        elif key in _ERASE and field == "toggle_key":
            self._set_binding("")
        elif key.startswith("<") and key.endswith(">") and key[1:-1] in _FUNCTIONS:
            self._set_binding(key[1:-1])
        elif key:
            self.error = "Выберите одну из указанных кнопок"

    def _open_color(self, field):
        self.color_field = field
        self.saved_color = self.draft[field]
        self.color = ""
        self.page = "color"

    def _preview_color(self):
        value = _rgb_from_hex(self.color)
        if value is not None:
            self.draft[self.color_field] = value if self.color_field == "color" else "#" + self.color
        elif self.color_field == "ui_color":
            self.draft["ui_color"] = ""
        else:
            self.draft["color"] = self.saved_color

    def _sample_color(self):
        """Fill the target colour from the middle of the configured zone."""
        try:
            from .. import screen
            from ..detect import _rgb_u8
            import numpy as np

            width, height = self.cfg.zone_px()
            offset_x, offset_y = self.cfg.zone_offset()
            capture = screen.make_capture((width, height), self.cfg.monitor(),
                                          offset_x, offset_y)
            try:
                frame = capture.grab()
            finally:
                capture.close()
            rgb = _rgb_u8(frame)
            # A median keeps one bright pixel (the crosshair itself) from
            # deciding the colour of the whole zone.
            red, green, blue = (int(np.median(rgb[:, channel])) for channel in range(3))
        except Exception:
            self.error = "Не удалось прочитать зону. Проверьте монитор и доступ к захвату"
            return
        self.color = f"{red:02X}{green:02X}{blue:02X}"
        self._preview_color()
        self.notice = "Цвет взят из центра зоны"

    def _color(self, key):
        key = key.lower().translate(_HEX_ALIAS)
        if key in _ENTER:
            if len(self.color) not in (0, 6):
                self.error = "Введите шесть знаков или очистите поле для цвета палитры"
                return
            if not self.color and self.color_field == "ui_color":
                self.draft["ui_color"] = ""
            self.page = "settings"
        elif key in _ERASE:
            self.color = self.color[:-1]
            self._preview_color()
        elif self.color_field == "color" and key in ("t", "е"):
            self._sample_color()
        elif len(key) == 1 and key in "0123456789abcdef" and len(self.color) < 6:
            self.color += key.upper()
            self._preview_color()

    def _exchange(self, exporting):
        try:
            other = transfer.existing(self.cfg.path)
        except (ValueError, OSError):
            self.error = f"Проверьте формат, целостность и доступ к {transfer.FILENAME}"
            return
        if exporting:
            try:
                self.export = transfer.portable(self.cfg.data)
            except ValueError:
                self.error = "Проверьте настройки кнопок и панели перед экспортом"
                return
            self.destination = other
            self.page = "export"
        elif other is None:
            self.error = f"Положите {transfer.FILENAME} рядом с файлом настроек"
        elif other == profiles.snapshot(self.original):
            self.notice = "Настройки уже совпадают"
        else:
            self.draft = {**self.original, **other, "profile_name": ""}
            self._review()
            if self.page == "review":
                self.imported = other
            else:
                self.draft = dict(self.original)

    def _review(self):
        self.changes = {key: value for key, value in self.draft.items()
                        if self.original[key] != value}
        issues = self._conflicts()
        if not self.changes:
            self.error = "Настройки уже совпадают"
        elif issues:
            self.error = issues[0]
        else:
            self.previous, self.page = self.page, "review"

    def _go(self, page, index=0):
        self.page, self.index = page, index

    def _count(self):
        if self.page == "settings":
            return len(_SETTINGS_FIELDS)
        if self.page == "history":
            return len(self.history)
        return len(self.items)

    def handle(self, key):
        """Return None while editing, {} on cancellation, or validated fields to apply."""
        self.error = ""
        self.notice = ""
        try:
            return self._handle(key)
        except (OSError, ValueError, RecursionError):
            self.error = "Операция отменена. Проверьте целостность файла и доступ к нему"

    def _handle(self, key):
        if key == "\x1b":
            if self.page == "review":
                self.page = self.previous
                if self.page != "settings":
                    self.draft = dict(self.original)
                    self.imported = None
            elif self.page in ("bind", "color"):
                if self.page == "color":
                    self.draft[self.color_field] = self.saved_color
                self.page = "settings"
            elif self.page == "export":
                self.page = "profiles"
            elif self.page in ("history", "name", "delete", "overwrite"):
                self._go("profiles")
            else:
                return {}
            return
        if self.page == "bind":
            return self._bind(key)
        if self.page == "color":
            return self._color(key)
        if self.page == "name":
            if key in _ENTER:
                name = self.name.strip()
                if not name or not (name[0].isalnum() or name[0] == "_"):
                    self.error = "Начните с буквы или цифры"
                elif name.casefold() in {key.casefold() for key in self.items}:
                    self.error = "Такое имя уже занято"
                elif self._conflicts():
                    self.error = self._conflicts()[0]
                else:
                    self.items = profiles.edit(self.cfg.path, name, self.cfg.data)
                    self._go("profiles", list(self.items).index(name))
            elif key in _ERASE:
                self.name = self.name[:-1]
            elif key == "\t" and self.name:
                self.name = (self.name[:-1] + self.name[-1].swapcase())[:24]
            elif len(self.name) < 24:
                # The physical P key stays available for pause, in either layout.
                char = {"[": "p", "]": "з"}.get(key, key)
                if len(char) == 1 and (char.isalnum() or char in (" ", "_", "-", ".")):
                    self.name += char
            return
        key = _ALIAS.get(key, key)
        if self.page == "review":
            if key in _ENTER:
                if self.imported is not None and transfer.existing(self.cfg.path) != self.imported:
                    self.error = "Файл изменился. Вернитесь назад и проверьте импорт заново"
                    return
                return dict(self.changes)
            return
        if self.page == "export":
            if key in _ENTER:
                transfer.write(self.cfg.path, self.export, previous=self.destination)
                self.notice = f"{transfer.FILENAME} сохранён рядом с файлом настроек"
                self.page = "profiles"
            return
        if self.page in ("delete", "overwrite"):
            if key in _ENTER:
                fields = None if self.page == "delete" else self.cfg.data
                self.items = profiles.edit(self.cfg.path, self.selected, fields,
                                           previous=self.items[self.selected])
                self._go("profiles", min(self.index, max(0, len(self.items) - 1)))
            return
        if key in ("[", "]"):
            self.index = (self.index + (1 if key == "]" else -1)) % max(1, self._count())
            return
        if self.page == "settings":
            field = self._field()
            if key in ("-", "+", "="):
                self.draft[field] = _step(field, self.draft[field], -1 if key == "-" else 1)
                if field in ("ui_compact", "ui_mini") and self.draft[field]:
                    self.draft["ui_compact" if field == "ui_mini" else "ui_mini"] = False
                if field == "ui_theme":
                    self.draft["ui_color"] = ""
            elif key in ("v", "f"):
                self._jump("ui_color" if key == "v" else "capture_fps")
            elif key == "b":
                if field not in _BINDINGS:
                    self._jump("gate_button")
                self.bind_ready = False
                self.page = "bind"
            elif key == "c" and field in ("ui_color", "color"):
                self._open_color(field)
            elif key in _ENTER:
                changed = ({k: v for k, v in self.draft.items() if k != "profile_name"} !=
                           {k: v for k, v in self.original.items() if k != "profile_name"})
                self.draft["profile_name"] = "" if changed else self.original["profile_name"]
                self._review()
        elif self.page == "profiles":
            if key in ("i", "e"):
                self._exchange(key == "e")
            elif key == "h":
                self.history = profile_history.revisions(self.cfg.path)[:profile_history.HISTORY_LIMIT]
                self._go("history")
            elif key == "n":
                if len(self.items) >= profiles.MAX_PRESETS:
                    self.error = "Все 9 мест заняты. Можно обновить или удалить профиль"
                else:
                    self.name = ""
                    self._go("name")
            elif self.items:
                if len(key) == 1 and key in "123456789" and int(key) <= len(self.items):
                    self.index = int(key) - 1
                    key = "\r"
                self.selected = list(self.items)[self.index]
                if key in _ENTER:
                    self.draft = {**self.items[self.selected], "profile_name": self.selected}
                    self._review()
                elif key in ("x", "w"):
                    self.page = "delete" if key == "x" else "overwrite"
        elif self.page == "history" and self.history and key in _ENTER:
            self.draft = profiles.revision(self.cfg.path, self.history[self.index].id)
            self._review()

    def _list(self, values):
        start = min(max(0, self.index - 3), max(0, len(values) - 7))
        for i in range(start, min(start + 7, len(values))):
            label, value = values[i]
            yield (("› " if i == self.index else "  ") + label, value,
                   "brand" if i == self.index else None)

    def screen(self):
        rows = []
        keys = []
        error = self.error
        if self.page == "settings":
            field = self._field()
            rows.extend(self._list([(label, _show(k, self.draft[k])) for k, label in _SETTINGS_FIELDS.items()]))
            rows.append((f"{self.index + 1} / {len(_SETTINGS_FIELDS)}", _DESCRIPTIONS[field], "muted"))
            keys = [_SELECT, "[←→] Изменить", "[Enter] Проверить"]
            if field in ("ui_color", "color"):
                keys.append("[C] Ввести HEX")
            else:
                keys.append("[V] Вид")
            keys.extend(["[F] FPS", "[B] Кнопки"])
            issues = self._conflicts()
            error = error or (issues[0] if issues else "")
        elif self.page == "color":
            target = self.color_field
            current = _show(target, self.saved_color)
            rows = [("Поле", _DESCRIPTIONS[target], "muted"),
                    ("Текущий", current, None),
                    ("Новый цвет", "#" + self.color + "·" * (6 - len(self.color)), "brand"),
                    ("Образец", "Pupue · 0123456789 · АБВГД", "brand"),
                    ("Ввод", "0–9 и A–F, например 33E5D3", None)]
            if target == "color":
                rows.append(("Из зоны", "T берёт средний цвет центра зоны", "muted"))
                keys = ["[T] Взять из зоны", "[Backspace] Стереть", "[Enter] В черновик"]
            else:
                rows.append(("Контраст", "Тёмные цвета станут светлее", "muted"))
                rows.append(("Пустое поле", "Вернуть цвет палитры", "muted"))
                keys = ["[Backspace] Стереть", "[Enter] В черновик"]
        elif self.page == "bind":
            field = self._field()
            allowed = {"gate_button": "Мышь · Alt · Ctrl · Shift",
                       "toggle_key": "F1–F12"}[field]
            rows = [("Действие", profiles.FIELDS[field], "brand"),
                    ("Назначено", _show(field, self.draft[field]), None),
                    ("Доступно", allowed, None)]
            if not self.paused:
                rows.append(("Для назначения", "Нажмите P для паузы", "warn"))
            elif field == "toggle_key":
                rows.append(("Ввод", "Нажмите одну из клавиш F1–F12", "brand"))
            else:
                rows.append(("Ввод", "Кратко удерживайте кнопку" if self.bind_ready else
                             "Отпустите все кнопки", "brand"))
            rows.append(("Применение", "После проверки в настройках", "muted"))
            keys = ["[↑↓] Действие"]
            if field == "toggle_key":
                keys.append("[Backspace] Снять")
        elif self.page == "name":
            rows = [("Имя", self.name + "▏", "brand"),
                    ("Длина", f"{len(self.name)} / 24 · буквы, цифры, пробел, точка, дефис", None),
                    ("[P / З]", "Всегда управляет паузой. Для ввода p и з служат стрелки", "warn"),
                    ("Содержимое", "Текущие параметры панели, захвата и клавиш", "muted")]
            keys = ["[↑] Ввести p", "[↓] Ввести з", "[Tab] Регистр", "[Enter] Сохранить"]
        elif self.page == "profiles":
            rows.extend(self._list([(f"[{i + 1}]", name) for i, name in enumerate(self.items)]))
            if not self.items:
                rows.append(("Нет профилей", "Нажмите N, чтобы сохранить текущие настройки", "muted"))
            else:
                keys.extend([_SELECT, "[1–9/Enter] Открыть", "[W] Обновить", "[X] Удалить"])
            keys.extend(["[N] Новый", "[H] История", "[I] Импорт", "[E] Экспорт"])
        elif self.page == "export":
            replace = self.destination is not None
            rows = [("Файл", transfer.FILENAME, "brand"),
                    ("Запись", "Заменить существующий файл" if replace else "Создать новый файл",
                     "warn" if replace else "muted"),
                    ("Папка", "Рядом с файлом настроек", None),
                    ("Содержимое", "Панель, захват и кнопки", None),
                    ("Исключено", "Ключи и данные платы", "muted")]
            rows.extend((profiles.FIELDS[k], _show(k, v), None) for k, v in self.export.items())
            keys = ["[↑↓] Просмотр", "[Enter] Заменить" if replace else "[Enter] Экспорт"]
        elif self.page == "history":
            rows.extend(self._list([(r.saved_at.astimezone().strftime("%d.%m %H:%M:%S"),
                                     f"Версия {len(self.history) - i} · {r.digest[:8]}")
                                    for i, r in enumerate(self.history)]))
            if not self.history:
                rows.append(("История пуста", "Здесь появятся предыдущие настройки", "muted"))
            else:
                keys = [_SELECT, "[Enter] Сравнить"]
        elif self.page == "review":
            labels = {**profiles.FIELDS, **_EXTRA_FIELDS, "profile_name": "Профиль"}
            if self.imported is not None:
                rows.append(("Импорт", transfer.FILENAME + " · только указанные изменения", "brand"))
            restart = requires_reload(self.changes)
            rows.append(("Применение", "Сеанс перезапустится с сохранением паузы" if restart else
                         "Сразу, без перезапуска сеанса", "warn" if restart else "muted"))
            rows.extend((labels[k], f"{_show(k, self.original[k])} → {_show(k, v)}", None)
                        for k, v in self.changes.items())
            if len(rows) > 7:
                keys.append("[↑↓] Просмотр")
            if self.imported is not None:
                keys.append("[Enter] Импорт")
            else:
                keys.append("[Enter] Восстановить" if self.previous == "history" else "[Enter] Применить")
        else:
            prompt = ("Удалить этот профиль?" if self.page == "delete"
                      else "Заменить текущими настройками?")
            rows = [("Профиль", self.selected, "brand"), ("Подтверждение", prompt, "warn")]
            keys = ["[Enter] Подтвердить"]
        if error:
            rows.insert(0, ("Внимание", error, "warn"))
        elif self.notice:
            rows.insert(0, ("Готово", self.notice, "brand"))
        keys.append(_BACK)
        return _TITLE[self.page], rows, keys
