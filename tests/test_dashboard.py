"""Single-panel navigation, local presets and scope-limited rollback without devices."""

import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from core import config, profile_history, profiles
from core.ui.dashboard import fps_graph
from core.ui.editor import Editor
from tests.test_simple import FakeCapture, Hotkeys, SimpleTrigger, make_cfg
from tests.test_terminal_panel import Console, terminal


def _session(cfg, size=(80, 25)):
    panel = terminal.TerminalPanel(Console(), lambda: None, lambda: os.terminal_size(size), animate=False)
    tr = SimpleTrigger(cfg, capture=FakeCapture(), hotkeys_mod=Hotkeys(), panel=panel, console_key=lambda: "")
    tr._setup_done = True
    tr._draw(force=True)
    return tr


def _plain(tr):
    return "\n".join(terminal._ESCAPES.sub("", row) for row in tr.panel._last_frame)


def _type(tr, keys):
    for key in keys:
        tr.console_key = lambda: key
        tr._terminal_action()


def run(h):
    h.section("dashboard: conflict validation and graph")
    h.falsy("stock defaults are valid", profiles.binding_conflicts(config.DEFAULTS))
    for key in ("p", "S", "0x50", "0x1b", "0x28", "0x06", "not-a-key"):
        h.truthy(f"{key} collides or is invalid", profiles.binding_conflicts({"toggle_key": key}))
    h.truthy("pass-through aliases collide", profiles.binding_conflicts({"gate_button": "m5", "toggle_key": "0x06"}))
    h.truthy("a generic modifier covers both sides",
             profiles.binding_conflicts({"gate_button": "leftalt", "toggle_key": "alt"}))
    h.falsy("opposite sides are independent",
            profiles.binding_conflicts({"gate_button": "leftalt", "toggle_key": "ralt"}))
    h.truthy("no false zero during startup", "Ожидание" in fps_graph([]))
    h.eq("summary contains only the latest 30 samples",
         fps_graph(range(61)), "Мин. 31 · Сред. 45,5 · Макс. 60 FPS")
    h.eq("zero-rate series is valid", fps_graph([0] * 30), "Мин. 0 · Сред. 0,0 · Макс. 0 FPS")

    with TemporaryDirectory() as folder:
        path = Path(folder) / "config.json"
        cfg = make_cfg(dry_run=False)
        cfg.path = str(path)
        cfg.data["hid_serial"] = "private-serial"
        cfg.save()
        cfg.data["dry_run"] = True  # Simulate a command-line override.
        original = path.read_bytes()
        h.section("dashboard: navigation and save")
        tr = _session(cfg)
        h.truthy("main monitor has RU headings, FPS and controls",
                 all(word in _plain(tr) for word in ("Мониторинг", "Сеанс", "FPS", "[K] Кратко", "Журнал")))
        _type(tr, "л")
        h.truthy("compact mode hides log and chart, retains pause",
                 "Журнал" not in _plain(tr) and "FPS" not in _plain(tr) and "[P] Пауза" in _plain(tr))
        _type(tr, "kр")
        h.truthy("RU aliases open help", "Управление" in _plain(tr))
        _type(tr, "fgt")
        h.falsy("help never dispatches incompatible shortcuts",
                tr.flash_requested or tr.gate_edit_requested or not tr.trigger_on)
        _type(tr, "\x1bы+\r")
        h.truthy("pending changes show the exact diff", "выкл → вкл" in _plain(tr))
        _type(tr, "\x1b\x1b")
        h.eq("escape cancels without writing", path.read_bytes(), original)
        _type(tr, "s+\rp")
        tr._draw(force=True)
        h.truthy("pause stays available while reviewing", tr.paused and "[P] Продолжить" in _plain(tr))
        with patch.object(config, "update_profile_fields", side_effect=OSError("test")):
            _type(tr, "\r")
        h.truthy("a failed save stays in the editor",
                 not tr._exit and not cfg.data["ui_compact"] and "Сохранение не удалось" in _plain(tr))
        _type(tr, "\r")
        h.truthy("appearance applies in place while retaining pause",
                 not tr.settings_reload_requested and not tr._exit and tr.paused and tr._compact
                 and "[P] Продолжить" in _plain(tr))
        disk = config.load(path)
        h.truthy("save merges only edited fields", disk.get("ui_compact") and not disk.get("dry_run")
                 and cfg.get("dry_run") and disk.get("hid_serial") == "private-serial")
        h.section("dashboard: named presets and rollback")
        tr = _session(cfg)
        _type(tr, "гт[\t]Aз")
        h.truthy("name entry reserves pause and provides both letters via arrows",
                 tr.paused and tr._editor.name == "PзA" and "Ввести з" in _plain(tr))
        _type(tr, "p\x1bтдом\r")
        h.eq("saved named preset contains only listed fields",
             profiles.presets(path), {"дом": profiles.snapshot(cfg.data)})
        stored = profiles._path(path).read_text(encoding="utf-8")
        h.falsy("no identity or runtime flags in presets",
                any(private in stored for private in ("hid_serial", "private-serial", "auth_key", "dry_run")))
        _type(tr, "1")
        h.truthy("numeric selection opens review", "→ дом" in _plain(tr))
        _type(tr, "\r")
        h.eq("preset can be activated by name", config.load(path).get("profile_name"), "дом")
        h.raises("duplicate casefold name refused", ValueError, profiles.edit, path, "Дом", cfg.data)
        h.raises("path separators cannot create a path", ValueError, profiles.edit, path, "../test", cfg.data)
        h.raises("conflicting key cannot enter presets", ValueError, profiles.edit, path, "bad",
                 {**cfg.data, "toggle_key": "p"})
        h.raises("stale overwrite refused", ValueError, profiles.edit, path, "дом", cfg.data, previous={})
        tr = _session(cfg)
        _type(tr, "uh]\r")
        h.truthy("history provides a scoped rollback diff",
                 "[Enter] Восстановить" in _plain(tr) and "вкл → выкл" in _plain(tr))
        _type(tr, "\r")
        disk = config.load(path)
        h.truthy("rollback preserves non-editable flags and credentials",
                 not disk.get("ui_compact") and not disk.get("dry_run") and
                 disk.get("hid_serial") == "private-serial" and cfg.get("dry_run"))
        tr = _session(cfg)
        _type(tr, "ux\x1b")
        h.truthy("cancelling preset deletion leaves data", profiles.presets(path))
        _type(tr, "x\r")
        h.eq("confirmed deletion only removes the preset", profiles.presets(path), {})
        records = profile_history.revisions(path)
        file = profile_history._folder(path) / f"{records[0].id}.json"
        file.write_bytes(b"{}")
        h.raises("damaged revisions fail verification", ValueError, profiles.revision, path, records[0].id)
        profiles._path(path).write_bytes(b'{"bad":{"dry_run":false}}')
        h.raises("overbroad import refused", ValueError, profiles.presets, path)
        tr = _session(cfg)
        _type(tr, "u")
        h.truthy("malformed file is visible without crashing", "недоступен" in _plain(tr))
        cfg.source_ok = False
        _type(tr, "\x1bs")
        h.truthy("fallback profile is read-only", tr._editor is None and "чтения" in _plain(tr))
        cfg.source_ok = True
        cfg.profile_restricted = True
        _type(tr, "u")
        h.truthy("restricted profile is read-only", tr._editor is None and "чтения" in _plain(tr))

        h.section("dashboard: long screens and collision hints")
        tr = _session(cfg, (80, 12))
        tr._diag_on = True
        tr._diag_rows = [("Session", "Paused", "warn")] + [(f"Тест {i}", str(i), None) for i in range(32)]
        tr._draw(force=True)
        h.truthy("overflow shows scroll hint", "↑↓" in _plain(tr) and "Тест 31" not in _plain(tr))
        _type(tr, "]" * 45)
        h.truthy("bottom reachable without losing actions",
                 "Тест 31" in _plain(tr) and "[D/Esc] Назад" in _plain(tr))
        editor = Editor(cfg, "settings")
        editor.draft["toggle_key"] = "p"
        editor.handle("\r")
        h.truthy("conflicts block review and show a useful error",
                 editor.page == "settings" and "занята" in editor.error)
        _command_checks(h, Path(folder) / "panel.json")
        _live_checks(h, Path(folder) / "live.json")
        _instruments(h)
        _journal_pages(h, Path(folder) / "offline")


def _command_checks(h, path):
    h.section("dashboard: commands, mini, persistent options")
    cfg = make_cfg(dry_run=True)
    cfg.path = str(path)
    cfg.save()
    before = path.read_bytes()
    tr = _session(cfg)
    _type(tr, ".мини\r")
    h.truthy("mini has pause, board and capture without log or graph",
             tr._mini and "[P] Пауза" in _plain(tr) and "Плата" in _plain(tr)
             and "Захват" in _plain(tr) and "Журнал" not in _plain(tr)
             and len(tr.panel._last_frame) <= 7)
    _type(tr, "k/no-match\rgft")
    h.truthy("unknown commands cannot dispatch actions",
             "Нет совпадений" in _plain(tr) and not tr.flash_requested and
             not tr.gate_edit_requested and tr.trigger_on and not tr._mini)
    _type(tr, "\x1b/eco\r")
    h.truthy("economy changes only rendering", tr.panel._eco and tr.armed and not tr.paused)
    with patch.object(tr.panel, "resource_status", return_value="CPU 12% · RAM 25% · GPU — · ACPI —"):
        _type(tr, "/ресурсы\r")
        h.truthy("resource toggle shows real or missing counters", "CPU 12%" in _plain(tr))
        _type(tr, "/stats\r")
    for query, callback in (("сеансы", "history"), ("восстановление", "recovery"),
                            ("стенд", "lab"), ("обновления", "updates"), ("повтор", "replay"),
                            ("доктор", "doctor"), ("старт", "startup"), ("копия", "restorepoint")):
        with patch.object(tr, "_dashboard_extension", return_value=[("Сводка", "Готово", None)]) as view:
            _type(tr, "/" + query + "\rfg")
            tr._draw(force=True)
            h.truthy("read once and show " + query, view.call_count == 1 and
                     view.call_args.args == (callback,) and "Готово" in _plain(tr) and not tr._exit)
            _type(tr, "\x1b\x1b")
    with (patch.object(tr, "_request_backup") as save,
          patch.object(tr, "_dashboard_extension", return_value=[("Сводка", "Готово", None)])):
        _type(tr, "/write\x1b/restore\r")
        h.eq("selecting a backup page does not create one", save.call_count, 0)
        _type(tr, "\x1b\x1b/сохранить копию\r")
        h.truthy("only explicit creation opens a fresh backup page",
                 save.call_count == 1 and tr._palette_menu.detail == "restorepoint")
        _type(tr, "\x1b\x1b")
    _type(tr, "/з")
    tr._draw(force=True)
    h.truthy("Russian P still pauses inside commands", tr.paused and "[P] Продолжить" in _plain(tr))
    _type(tr, "p\x1b")
    h.eq("session commands never write configuration", path.read_bytes(), before)
    _type(tr, "/настройки\r")
    for key in ("ui_theme", "ui_speed", "ui_order", "ui_mini", "ui_eco"):
        tr._editor._jump(key)
        _type(tr, "+")
    _type(tr, "\r\r")
    disk = config.load(path)
    h.truthy("all visual options save after review",
             disk.get("ui_theme") == "aqua" and disk.get("ui_speed") == "fast" and
             disk.get("ui_order") == "capture" and disk.get("ui_mini") and disk.get("ui_eco"))
    disk.data["ui_mini"] = False
    view = _plain(_session(disk))
    h.truthy("custom order puts capture before controls", 0 < view.index("ЗАХВАТ") < view.index("Кнопка [G]"))
    old = {key: config.DEFAULTS[key] for key in profiles._LEGACY_KEYS if key in config.DEFAULTS}
    old["ai_key"] = "rmb"
    profiles._path(path).write_text(json.dumps({"old": old}), encoding="utf-8")
    h.eq("complete previous profile upgrades in memory", profiles.presets(path)["old"], profiles.snapshot(old))
    old.pop("monitor")
    profiles._path(path).write_text(json.dumps({"broken": old}), encoding="utf-8")
    h.raises("partial previous profile remains invalid", ValueError, profiles.presets, path)


def _live_checks(h, path):
    h.section("dashboard: reversible preview and in-place FPS changes")
    cfg = make_cfg(dry_run=True)
    cfg.path = str(path)
    cfg.save()
    initial = path.read_bytes()
    tr = _session(cfg, (122, 32))
    _type(tr, "svc88ddff")
    h.truthy("typed accent previews without persisting",
             tr.panel._accent == (136, 221, 255) and path.read_bytes() == initial)
    _type(tr, "\x1b\x1b")
    h.truthy("discarded preview restores original palette",
             tr.panel._accent == terminal._ACCENT["silver"] and path.read_bytes() == initial)
    _type(tr, "sf+vc88ddff\r\r")
    pending = tr._editor.draft["capture_fps"]
    h.truthy("changing cadence only previews settings before save",
             pending == 75 and tr._capture_hz == 60 and not tr.paused and not tr._exit)
    _type(tr, "\r")
    h.truthy("one transaction applies cadence, palette and label without exiting",
             tr._capture_hz == pending and tr.panel._fps_cap == pending and not tr._exit
             and config.load(path).get("ui_color") == "#88DDFF" and f"{pending} FPS" in _plain(tr))
    _type(tr, "psb")
    h.eq("binding panel opens with explicit pause", tr._editor.page, "bind")
    tr.console_key = lambda: ""
    tr.console_key.focused = lambda: True
    tr._terminal_action()
    tr.console_key.focused = lambda: False
    tr.hotkeys.down.add("xbutton1")
    tr._terminal_action()
    tr.console_key.focused = lambda: True
    tr._terminal_action()
    h.truthy("a held button from another window cannot be assigned",
             tr.paused and tr._editor.page == "bind" and not tr._editor.bind_ready)
    tr.hotkeys.down.clear()
    tr._terminal_action()
    tr.hotkeys.down.add("xbutton1")
    tr._terminal_action()
    h.truthy("fresh press goes to draft only",
             tr._editor.page == "settings" and tr._editor.draft["gate_button"] == "xbutton1"
             and cfg.gate_button() != "xbutton1")
    _type(tr, "\x1bp")
    h.truthy("escape then P retains the original gate", not tr.paused and cfg.gate_button() != "xbutton1")


def _instruments(h):
    h.section("dashboard: trends and physical button display")
    for size in ((122, 32), (80, 25)):
        tr = _session(make_cfg(), size)
        tr._fps_history.extend((59, 60, 58))
        for index in range(1, 61):
            tr._measurements.observe("frame_gap", index)
            tr._measurements.observe("usb", 1.25)
        with patch.object(tr.panel, "cpu_history", return_value=(8.0, 40.2)):
            _type(tr, "/графики\r")
            page = _plain(tr)
            h.truthy(f"all charts fit {size}", all(term in page for term in
                     ("58,0 FPS", "p95 57,00 мс", "p99 60,00 мс", "1,25 мс", "40,2 %", "[P] Пауза"))
                     and len(tr.panel._last_frame) <= size[1]
                     and all(sum(map(terminal._cell, row)) < size[0] for row in page.splitlines()))
            h.truthy("real VT charts use cells with restored background",
                     sum(line.endswith(terminal._DEFAULT_BG) for line in tr.panel._last_frame) >= 12)
            _type(tr, "\x1b\x1b")
        _type(tr, "dm")
        now = 42.0
        tr.clock = lambda: now
        board = dict(reports=90, dropped=0, mouse_len=8, physical_buttons=31, physical_recent=True,
                     buttons_seen=31, last_wheel=-1, wheel_events=1, mouse_ready=True)
        tr._mouse_observation.update(now, board)
        tr._draw(force=True)
        h.truthy("initial silhouette highlights all buttons and ignores a historic wheel count",
                 "Нажаты ЛКМ ПКМ СКМ М4 М5" in _plain(tr) and "Колесо  вниз" not in _plain(tr))
        now += 0.1
        tr._mouse_observation.update(now, {**board, "wheel_events": 2, "physical_buttons": 16})
        tr._draw(force=True)
        h.truthy("fresh sample flashes wheel and drops released buttons",
                 "Колесо  вниз" in _plain(tr) and "Нажаты М5" in _plain(tr))
        now += 1.05
        tr._draw(force=True)
        h.truthy("stale telemetry cannot keep any visual press active",
                 "Ожидание свежих данных" in _plain(tr) and "Колесо  вниз" not in _plain(tr))
        tr.panel.close()


def _journal_pages(h, folder):
    """Index real local reports and render them without a device or a running recorder."""
    from core import diagnostics, firmware_update, hardware_lab, paths
    from core.runtime import journal

    h.section("dashboard: five real local pages")
    folder.mkdir()
    cfg = make_cfg(dry_run=True)
    cfg.path = str(folder / "config.json")
    cfg.save()
    with (patch.object(diagnostics, "report_folder", return_value=folder),
          patch.object(firmware_update, "_backup_folder", return_value=folder / "backups"),
          patch.object(paths, "app_dir", return_value=folder)):
        source = _session(cfg)
        prior = journal.Session(source)
        prior.file.parent.mkdir()
        prior.file = prior.file.parent / "session-20261122-130457-111110.json"
        prior.snapshot()
        source._frames, source._errors = 240, 1
        prior.started -= 2
        prior.snapshot()
        prior.save("warning")
        prior.file.with_name("session-20261122-130458-111110.json").write_bytes(b"{")
        prior.file.with_name("session-20261337-999999-111110.json").write_bytes(prior.file.read_bytes())
        lab = hardware_lab.Lab(cfg)
        lab.before = lab.post = {}
        for at, count in ((0, 100), (1, 567)):
            lab.observe(at, dict(state=0, trigger_on=False, reports=count, mouse_ready=True,
                                 mouse_len=4, usb_disconnects=0))
        reports = folder / "lab"
        reports.mkdir()
        (reports / "lab-01.json").write_text(json.dumps(lab.report(1)), encoding="utf-8")
        (reports / "lab-02.json").write_bytes(b"{}")
        tr = _session(cfg, (100, 25))
        tr._recorder = journal.Session(tr)
        current = tr.clock()
        tr.clock = lambda: current
        _type(tr, "/обновления\r")
        h.truthy("update page accessible before the worker finishes", "Проверяю локальную папку" in _plain(tr))
        tr._recorder._index()
        current += 1.1
        tr._draw(force=True)
        h.truthy("open page refreshes after indexing without reopening", "Нет пакета в папке updates" in _plain(tr))
        _type(tr, "\x1b\x1b")
        h.eq("bad dates and corrupt sessions skipped", len(tr._recorder.previous), 1)
        before = {p: p.read_bytes() for p in folder.rglob("*") if p.is_file()}
        for query, markers in (("сеансы", ("22.11 13:04", "240 кадров", "Есть замечания")),
                               ("повтор", ("Прошлый сеанс", "ошибки +1", "--replay")),
                               ("стенд", ("Отчёты мыши", "467", "--hardware-lab")),
                               ("восстановление", ("Резерв профиля", "Копии прошивки", "--recovery")),
                               ("обновления", ("Нет пакета в папке updates",))):
            _type(tr, "/" + query + "\r")
            page = _plain(tr)
            h.truthy("local panel " + query, all(marker in page for marker in markers)
                     and "[P] Пауза" in page and "[Esc] Команды" in page)
            _type(tr, "\x1b\x1b")
            h.truthy("return to dashboard after " + query, "Мониторинг" in _plain(tr))
        h.eq("all pages read only", {p: p.read_bytes() for p in folder.rglob("*") if p.is_file()}, before)
        h.truthy("pages leave capture, controller and action state untouched",
                 tr.link is None and not tr.paused and not tr._exit and tr.trigger_on and tr._frames == 0)
