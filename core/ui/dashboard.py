"""View logic for the single-console dashboard."""

from .. import codec, config
from ..runtime.pacing import capture_rate
from .commands import Commands
from .editor import (Editor, LIVE_FIELDS, _LIVE_BOARD_FIELDS,
                     _LIVE_DETECTOR_FIELDS, _LIVE_ZONE_FIELDS, requires_reload)


def fps_graph(history):
    """Readable statistics even on consoles without block-drawing glyphs."""
    data = tuple(history)[-30:]
    if not data:
        return "Ожидание первого замера"
    mean = f"{sum(data) / len(data):.1f}".replace(".", ",")
    return f"Мин. {min(data):.0f} · Сред. {mean} · Макс. {max(data):.0f} FPS"


class DashboardMixin:
    def _init_dashboard(self):
        self.settings_reload_requested = False
        self._compact = bool(self.cfg.get("ui_compact", False))
        self._mini = bool(self.cfg.get("ui_mini", False))
        self._eco = bool(self.cfg.get("ui_eco", False))
        self._resources_on = bool(self.cfg.get("ui_resources", False))
        self._shimmer = getattr(self.panel, "_animate", self.cfg.get("ui_shimmer", True))
        self._palette_menu = None
        self._configure_panel()
        self._editor = None
        self._help_open = False
        self._dashboard_note = ""
        self._ui_latch = ""

    def _configure_panel(self, draft=None):
        if hasattr(type(self.panel), "configure"):
            source = self.cfg if draft is None else draft
            defaults = config.DEFAULTS
            preview = source.get("ui_shimmer", defaults["ui_shimmer"])
            self.panel.configure(
                theme=source.get("ui_theme", defaults["ui_theme"]),
                speed=source.get("ui_speed", defaults["ui_speed"]),
                shimmer=self._shimmer if preview == self.cfg.get("ui_shimmer", defaults["ui_shimmer"]) else preview,
                glow=source.get("ui_glow", defaults["ui_glow"]),
                stripe_width=source.get("ui_stripe_width", defaults["ui_stripe_width"]),
                motion=source.get("ui_motion", defaults["ui_motion"]),
                intro=source.get("ui_intro", defaults["ui_intro"]),
                color=source.get("ui_color", defaults["ui_color"]),
                density=source.get("ui_density", defaults["ui_density"]),
                fps_cap=capture_rate(self.cfg.get("capture_fps")),
                eco=self._eco if draft is None else source.get("ui_eco", self._eco))

    def _apply_edits(self, changes):
        self.cfg.data.update(changes)
        if requires_reload(changes):
            self.resume_armed_after_edit = self._resume_after_pause if self.paused else self.armed
            self.settings_reload_requested = True
            self._exit = True
            return
        self._compact = changes.get("ui_compact", self._compact)
        self._mini = changes.get("ui_mini", self._mini)
        self._eco = changes.get("ui_eco", self._eco)
        self._resources_on = changes.get("ui_resources", self._resources_on)
        self._shimmer = changes.get("ui_shimmer", self._shimmer)
        if "capture_fps" in changes:
            self._apply_capture_limit()
        if "capture_fps" in changes or any(field.startswith("ui_") for field in changes):
            self._configure_panel()
        self._apply_live_trigger(changes)
        self._say("Настройки сохранены")

    def _apply_live_trigger(self, changes):
        """Apply timing, colour, zone and appearance edits without a restart."""
        detector_changed = any(field in _LIVE_DETECTOR_FIELDS for field in changes)
        zone_changed = any(field in _LIVE_ZONE_FIELDS for field in changes)
        board_changed = any(field in _LIVE_BOARD_FIELDS for field in changes)
        if detector_changed or zone_changed:
            # Drop the old sight at once: a stale "colour present" must not
            # keep the board firing while capture or detector is rebuilt.
            if self.capture is not None:
                self._report_state(False)
        if zone_changed and self.capture is not None:
            self._release_capture()
            self._reset_frame_gap()
            self._capture_retry_at = self.clock()
        if detector_changed:
            try:
                from .. import detect
                self.detector = detect.Detector(self.cfg)
            except Exception as error:
                self._warn(f"detector update failed: {type(error).__name__}: {error}")
        if board_changed and not self.dry_run and self.link is not None and self.link.connected():
            if self.armed:
                if not self._push_policy(quiet=True):
                    self._warn("live board timing update failed; keeping the previous policy")
                    self._disarm("board state write failed")
            else:
                # Next _arm() pushes the complete policy anyway; keep the
                # board's idle timing current while it is still reachable.
                try:
                    self.link.set_timing(*self.cfg.timing())
                except Exception as error:
                    self._warn(f"live board timing update failed: {type(error).__name__}: {error}")

    def _detail_rows(self, name):
        perf = getattr(getattr(self, "_recorder", None), "performance", None)
        if name == "load":
            from ..runtime.performance import rows
            from ..runtime.trend import rows as history
            if not perf or not perf.latest:
                return [("Нагрузка", "Сбор данных…", "muted")]
            return rows(perf.latest) + history(getattr(getattr(self._recorder, "trend", None), "points", ()))
        if name != "performance":
            return self._dashboard_extension(name)
        from .instruments import performance
        # Do not subscribe to PDH GPU/ACPI counters solely to draw a CPU chart.
        cpu = perf.cpu_history if perf and not self._resources_on else self.panel.cpu_history()
        return performance(self._fps_history, self._measurements, cpu,
                           capture_rate(self.cfg.get("capture_fps")), self.dry_run,
                           charts=perf.charts if perf else None)

    def _palette_action(self, key):
        menu = self._palette_menu
        if menu.detail and key in ("[", "]"):
            self.panel.scroll(1 if key == "]" else -1)
            return
        action = menu.handle(key)
        if not action:
            return
        if action == "backup":
            self._request_backup()
            menu.show("restorepoint")
            return
        if action in ("history", "recovery", "lab", "updates", "replay", "doctor",
                      "startup", "performance", "load", "restorepoint"):
            menu.show(action)
            return
        self._palette_menu = None
        if action == "mini":
            self._mini = not self._mini
        elif action == "stats":
            self._resources_on = not self._resources_on
            if self._resources_on:
                self._mini = False
        elif action == "eco":
            self._eco = not self._eco
            self._configure_panel()
        elif action == "diag":
            self._toggle_diag()
        elif action in ("set", "saved"):
            if self._writable():
                self._editor = Editor(self.cfg, "profiles" if action == "saved" else "settings")
            else:
                self._dashboard_note = "Настройки только для чтения. Проверьте основной файл"

    def _dashboard_key(self, key, raw=None):
        if self.panel is None:
            return False
        native = getattr(self.console_key, "edge_events", False) is True
        if self._ui_latch and (native or not self.hotkeys.is_down(self._ui_latch)):
            self._ui_latch = ""
        if key in ("p", "з"):
            if self._editor and self._editor.page == "bind":
                self._editor.bind_ready = False
            return False
        if self._editor:
            self._editor.paused = self.paused
        if self.paused and self._editor and self._editor.page == "bind" and not key:
            # Only listen to mouse buttons and modifiers when assigning a local shortcut.
            focused = getattr(self.console_key, "focused", None)
            try:
                if not callable(focused) or not focused():
                    self._editor.bind_ready = False
                elif self._editor.poll_bind(self.hotkeys.is_down):
                    self._draw(force=True)
                    return True
            except OSError:
                self._editor.bind_ready = False
        if not key:
            return False
        command = {"ы": "s", "р": "h", "г": "u", "л": "k"}.get(key, key)
        if self._palette_menu:
            self._palette_action(key)
        elif key in ("[", "]") and (self._diag_on or self._help_open or
                                    self._editor is None and (self._mini or self._compact) or
                                    self._editor and self._editor.page in ("review", "export")):
            self.panel.scroll(1 if key == "]" else -1)
        elif self._help_open:
            if key == "\x1b" or command == "h" and self._ui_latch != "h":
                self._help_open = False
                if command == "h":
                    self._ui_latch = "h"
        elif self._editor is not None:
            changes = self._editor.handle(raw if raw and self._editor.page == "name" else key)
            if changes:
                try:
                    if not self._writable():
                        raise ValueError("Read-only profile")
                    config.update_profile_fields(self.cfg.path, changes)
                except (ValueError, OSError, RecursionError):
                    self._editor.error = "Сохранение не удалось. Проверьте конфигурацию и доступ к ней"
                else:
                    self._apply_edits(changes)
                    self._editor = None
            elif changes is not None:
                self._editor = None
            if self._editor is None:
                self._configure_panel()
        elif key in ("/", ".") and not self._diag_on:
            self._palette_menu = Commands()
            self._dashboard_note = ""
        elif command in ("s", "h", "k", "u") and not self._diag_on:
            if self._ui_latch == command:
                return True
            self._ui_latch = command
            self._dashboard_note = ""
            if command == "k":
                self._compact = not (self._mini or self._compact)
                self._mini = False
            elif command == "h":
                self._help_open = True
            elif not self._writable():
                self._dashboard_note = "Настройки только для чтения. Проверьте основной файл"
            else:
                self._editor = Editor(self.cfg, "profiles" if command == "u" else "settings")
        else:
            return False
        self._draw(force=True)
        return True

    def _writable(self):
        return self.cfg.source_ok and not getattr(self.cfg, "profile_restricted", False)

    def _draw_menu(self, now, force):
        if self._palette_menu:
            self._palette_menu.refresh(now, self._detail_rows)
            heading, rows, keys = self._palette_menu.screen(
                {"mini": self._mini, "stats": self._resources_on, "eco": self._eco})
        elif self._help_open:
            heading = "Управление"
            rows = [("Клавиши", "Работают в русской и английской раскладках", "brand"),
                    ("[P]", "Пауза и продолжение, в том числе в меню", None),
                    ("[/] или [.]", "Команды. Введите название или выберите стрелками", None),
                    ("[/] → Графики", "FPS, интервал кадров, задержка USB и CPU", None),
                    ("[/] → Доктор", "Состояние программы и рекомендации", None),
                    ("[D]", "Диагностика, отчёты и состояние USB", None),
                    ("[D] → [R] / [B]", "Сохранить отчёт или сравнить два последних", None),
                    ("[K]", "Вид панели до конца сеанса. Постоянный вид задаётся в S", None),
                    ("[S]", "[V] Вид · [F] Лимит FPS · [B] Кнопки", None),
                    ("[U]", "[E] Экспорт · [I] Импорт настроек", None),
                    ("[U] → [N]", "Сохранить текущие настройки под именем", None),
                    ("[U] → [H]", "Сравнить и вернуть прежние настройки панели, захвата и клавиш", None),
                    ("[G]", "Выбрать кнопку удержания", None)]
            if self.running and self._setup_done:
                rows.append(("[T]", "Включить или выключить проверку цвета", None))
                if not self.dry_run:
                    rows.append(("[D] → [M]", "Наблюдать за мышью с отключённым управлением", None))
                    if self._toggle_key:
                        rows.append((f"[{self._toggle_key}]", "Включить или отключить контроллер", None))
            if self.allow_flash:
                rows.append(("[F]", "Открыть мастер прошивки", None))
            keys = ["[Esc/H] Назад"]
        else:
            self._editor.paused = self.paused
            heading, rows, keys = self._editor.screen()
            self._configure_panel(self._editor.draft if self._editor.page in
                                  ("settings", "review", "color") else None)
        rows.insert(0, ("Session", *self._session_status(now)))
        if self.running and self._setup_done:
            keys.append(self._pause_hint())
        try:
            self.panel.render(rows, keys, force=force, heading=heading)
        except (OSError, ValueError):
            self.panel.close()
            self.panel = None
            self._editor = None
            self._help_open = False
            self._palette_menu = None

    def _draw(self, *, force=False):
        if self.panel is None:
            return
        if self.panel.closed is True:
            self.panel = None
            return
        ready = getattr(type(self.panel), "ready_to_render", None)
        if ready is not None and not force and not ready(self.panel):
            return
        now = self.clock()
        # Defer only ordinary refreshes in the last 2 ms of a capture slot.
        # Forced input feedback, paused sessions and overdue frames bypass this.
        if (ready is not None and not force and not self.paused and self._last_sample is not None
                and self._frame_pacer is not None and 0 < self._frame_pacer.remaining(now) <= 0.002):
            return
        self._phase = "dashboard"
        if ready is None:
            if not force and now < self._next_panel_refresh:
                return
            interval = getattr(self.panel, "refresh_interval", 0.1)
            self._next_panel_refresh = now + (interval if isinstance(interval, (int, float)) else 0.1)

        if self._help_open or self._editor is not None or self._palette_menu:
            self._draw_menu(now, force)
            return
        if self._diag_on:
            self._poll_report()
            if self._mouse_observation is not None and hasattr(type(self.panel), "set_mouse"):
                self.panel.set_mouse(self._mouse_observation, now, self.paused)
            self._draw_diagnostics(now, force)
            return

        state = self._session_status(now)
        board = self._controller_status(now)

        if self.paused and self.running:
            capture = ("Paused", "muted")
        elif self._capture_retry_at is not None and self.running:
            capture = ("Reopening display", "warn")
        elif self._capture_error:
            capture = ("Capture or detector error", "error")
        elif self.capture is None:
            capture = ("Not started", "muted")
        elif not self.running:
            capture = ("Released", "muted")
        else:
            box = getattr(self.capture, "box", None)
            width, height = box[2:] if box else self.cfg.zone_px(simple=True)
            backend = getattr(self.capture, "name", "screen").upper()
            monitor = getattr(self.capture, "monitor", self.cfg.monitor())
            fps = f" · {self._colour_fps:.1f} fps".replace(".", ",") if self._colour_fps is not None else ""
            if self._frame_pacer is not None and self._frame_pacer.limited:
                fps += " · лимит 60"
            capture = (f"{backend} · display {monitor} · {width}×{height}{fps}", "good")

        signal = ("Waiting for a frame", "muted")
        if self._last_present is not None and self.running and not self.paused and not self._capture_error:
            signal = ("Colour found", "good") if self._last_present else ("No match", "muted")
        gate = codec.gate_hotkey_name(self.cfg.gate_button()) or "none"
        if self.cfg.get("always_enabled", False):
            gate += " · always enabled"
        rows = [("Gate [G]" if self.console_key is not None else "Gate", gate, "brand"),
                ("Session", *state), ("Controller", *board), ("Capture", *capture),
                ("Last frame", *signal),
                ("Frames", f"{self._frames} captured · {self._errors} errors", None)]
        trigger_row = "on" if self.trigger_on else "off — press T"
        trigger_tone = "good" if self.trigger_on else "muted"
        if self.trigger_on and self._setup_done and not self.paused and not self.dry_run:
            if not self.armed:
                trigger_row = ("Отпустите кнопку удержания" if self._auto_resume_after_reconnect
                               else "Плата отключена")
                trigger_tone = "warn"
            elif (self._last_present is True and self._board_gate and now - self._board_stats_at <= 2
                  and self._board_stats.get("gate_held") is False):
                trigger_row = "Цвет есть · ждёт кнопку"
                trigger_tone = "muted"
        rows.append(("Trigger", trigger_row, trigger_tone))
        if self._compact or self._mini:
            rows = [row for row in rows if row[0] != "Last frame"]
        else:
            rows.append(("FPS · 30 с", fps_graph(self._fps_history), "brand"))
            if hasattr(type(self.panel), "set_history"):
                self.panel.set_history(self._fps_history)
        if self._dashboard_note:
            rows.append(("Внимание", self._dashboard_note, "warn"))
        profile = self.cfg.get("profile_name") or "Основной"
        if not self._writable():
            profile += " · только чтение"
        rows.append(("Profile", profile, None))
        if self.error and not self._setup_done:
            rows.append(("Error", self.error, "error"))
        if self._mini:
            keep = {"Session", "Controller", "Capture", "Frames", "Error", "Внимание"}
            rows = [row for row in rows if row[0] in keep or
                    row[0] == "Trigger" and not self.trigger_on or row[2] == "warn"]
        else:
            first = {"capture": "Capture", "controller": "Controller"}.get(self.cfg.get("ui_order"))
            if first:
                rows.sort(key=lambda row: row[0] != first)
            if self._resources_on and hasattr(type(self.panel), "resource_status"):
                rows.insert(6, ("Ресурсы ПК", self.panel.resource_status(), None))
        try:
            self.panel.render(rows, self._main_shortcuts(), force=force,
                              heading="Мини" if self._mini else "Кратко" if self._compact else None)
        except (OSError, ValueError):
            self.panel.close()
            self.panel = None

    def _pause_hint(self):
        return "[P] Resume" if self.paused else "[P] Pause"

    def _main_shortcuts(self):
        if self.console_key is None:
            return []
        keys = []
        active = self.running and self._setup_done
        if active:
            keys.append(self._pause_hint())
        keys.append("[D] Diagnostics")
        if self.panel is not None:
            keys.append("[/] Команды")
            if self._mini:
                return keys + ["[K] Подробно"]
            keys.extend(("[H] Помощь", "[K] Подробно" if self._compact else "[K] Кратко",
                         "[S] Настройки", "[U] Профили"))
            if self._compact:
                return keys
        if active:
            keys.append("[T] Stop colour check" if self.trigger_on else "[T] Start colour check")
        if self.panel is None:
            keys.append("[G] Change gate")
        if self.allow_flash:
            keys.append("[F] Firmware wizard")
        if active and not self.paused and self._toggle_key and not self.dry_run:
            keys.append(f"[{self._toggle_key}] " + ("Disarm controller" if self.armed else "Arm controller"))
        return keys

