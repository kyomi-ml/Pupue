"""Local command palette. Only explicitly listed pages and session views are selectable."""

_COMMANDS = (
    ("set", "Настройки", "Перейти к настройкам · S"),
    ("mini", "Мини", "Несколько строк"),
    ("eco", "Экономия", "Снизить нагрузку панели"),
    ("stats", "Ресурсы", "CPU, RAM, GPU, термозона ACPI"),
    ("history", "Сеансы", "История сеансов"),
    ("recovery", "Восстановление", "Состояние и варианты восстановления"),
    ("lab", "Стенд", "Сводка проверки оборудования"),
    ("updates", "Обновления", "Сведения о версии"),
    ("replay", "Повтор", "Просмотр сохранённых данных"),
    ("saved", "Профили", "Открыть список · U"),
    ("diag", "Диагностика", "Проверка соединения · D"),
    ("doctor", "Доктор", "Что требует внимания и как это исправить"),
    ("startup", "Старт", "Результаты проверки при запуске"),
    ("performance", "Графики", "FPS, время кадра, USB и нагрузка CPU"),
    ("load", "Процесс", "CPU по потокам, память, дескрипторы и задержки"),
    ("restorepoint", "Копия", "Сведения о резервной копии"),
    ("backup", "Сохранить копию", "Создать резервную копию"),
)
_TITLES = {key: title for key, title, _ in _COMMANDS}
# These short aliases avoid P, which always controls pause.
_ALIASES = {"performance": "charts", "backup": "write", "startup": "start",
            "restorepoint": "restore", "updates": "version", "replay": "view"}


class Commands:
    def __init__(self):
        self.query = ""
        self.index = 0
        self.detail = None
        self._rows = []
        self._refresh_at = 0

    def _matches(self):
        return [row for row in _COMMANDS if row[0].startswith(self.query) or
                row[1].replace(" ", "").casefold().startswith(self.query) or
                _ALIASES.get(row[0], "").startswith(self.query)]

    def handle(self, key):
        if self.detail:
            if key == "\x1b":
                self.detail = None
            return
        if key == "\x1b":
            return "close"
        choices = self._matches()
        if key in ("\r", "\n") and choices:
            return choices[self.index][0]
        if key in ("[", "]"):
            self.index = (self.index + (1 if key == "]" else -1)) % max(1, len(choices))
        elif key in ("\b", "\x7f"):
            self.query = self.query[:-1]
            self.index = 0
        elif key.isalpha() and len(self.query) < 24:
            self.query += key
            self.index = 0

    def show(self, name):
        self.detail = name
        self._refresh_at = float("-inf")

    def refresh(self, now, read_rows):
        """Pull only the in-memory summary. The session worker reads files asynchronously."""
        if not self.detail or now < self._refresh_at:
            return
        self._refresh_at = now + (0.25 if self.detail == "performance" else 1)
        try:
            self._rows = list(read_rows(self.detail)) or [("Данные", "Пока нет записей", "muted")]
        except (OSError, ValueError, RecursionError):
            self._rows = [("Данные", "Не удалось прочитать локальные данные", "warn")]

    def screen(self, switches):
        if self.detail:
            return _TITLES[self.detail], list(self._rows), ["[↑↓] Прокрутка", "[Esc] Команды"]
        rows = [("Поиск", "/" + self.query + "_  ·  Название на русском или английском", "brand")]
        choices = self._matches()
        for i, (name, title, summary) in enumerate(choices):
            if name in switches:
                summary = ("вкл" if switches[name] else "выкл") + " · " + summary
            selected = i == self.index
            summary = f"/{_ALIASES.get(name, name)}  ·  {summary}"
            rows.append((("› " if selected else "") + title, summary, "brand" if selected else None))
        if not choices:
            rows.append(("Нет совпадений", "Проверьте раскладку · Backspace удаляет символ", "warn"))
        rows.append(("До выхода", "Мини, ресурсы и экономия. Для сохранения откройте S", "muted"))
        return "Команды", rows, ["[↑↓] Выбор", "[Enter] Открыть", "[Esc] Назад"]
