"""Passive, aggregate-only USB Host Shield diagnostics."""
from datetime import datetime
import json
from pathlib import Path

from . import __version__, codec, config, diagnostics, power_diagnostics
from .hidlink import RawHidLink

_EVENTS = {1: "watchdog", 2: "brownout", 3: "USB init", 4: "USB state", 5: "USB restart", 6: "safe boot"}
_LAYOUT = {1: "XY8", 2: "XY8 + wheel", 3: "XY16 LE + wheel"}
_BRIDGE = ("poll_errors", "learning_reports", "other_reports", "policy_reports", "usb_wakeups", "movement_overflows")
EXTENDED = ("safe_boot", "eeprom_fault", "host_recovery_pending", "crash_streak",
            "recovery_attempts", "journal_seq", "policy_commits", "fault_history",
            "quick_edges", "long_holds", "manual_mouse_only", "descriptor_known", "descriptor_fallback",
            "last_poll_code", *_BRIDGE)
_COUNTERS = ("reports", "dropped", "malformed_reports", "wheel_events", "mouse_disconnects", "usb_disconnects")


def controller_rows(post):
    if not post or "safe_boot" not in post:
        return []
    history = ", ".join(_EVENTS.get(i, "?") for i in post["fault_history"])
    rows = [
        ("Режим платы", "Только мышь" if post["safe_boot"] else "Обычный", "warn" if post["safe_boot"] else "good"),
        ("Сбои запуска", str(post["crash_streak"]), "warn" if post["crash_streak"] else None),
        ("Восстановление USB", str(post["recovery_attempts"]), "warn" if post["host_recovery_pending"] else None),
        ("EEPROM", f"{post['policy_commits']} записей настроек с запуска" if not post["eeprom_fault"] else "Ошибка записи",
         "warn" if post["eeprom_fault"] else None),
        ("Журнал платы", history or "Пусто", None),
        ("Кнопки", f"≤5 мс · {post['quick_edges']}   ≥2 с · {post['long_holds']}", None),
    ]
    if "poll_errors" in post:
        rows.extend([
            ("Формат мыши", "По дескриптору" if post["descriptor_known"] else
             "По отчётам или ручной настройке" if post["descriptor_fallback"] else "По отчётам", None),
            ("Опрос Shield", f"Сбоев {post['poll_errors']} · код {post['last_poll_code']:02X} · пробуждений {post['usb_wakeups']}",
             "warn" if post["poll_errors"] else None),
            ("Пропущено", f"Обучение {post['learning_reports']} · другой ID/размер {post['other_reports']} · "
             f"профиль {post['policy_reports']}", None),
            ("Защита буфера", f"Досрочных отправок {post['movement_overflows']}", None),
        ])
    return rows


def layout(post, stats, requested):
    length = post.get("mouse_report_len") or stats.get("mouse_len")
    expected = None
    if length:
        expected = 1 if length == 3 else 2 if length in (4, 5) else 3 if 6 <= length <= 15 else None
    fmt = post.get("mouse_format")
    if stats.get("mouse_ready") is False or not length:
        state = "unobserved"
    elif requested and requested != length:
        state = "profile-mismatch"
    elif expected is None or fmt and fmt != expected:
        state = "check-format"
    else:
        state = "consistent" if fmt else "length-only"
    return dict(status=state, length=length, format=_LAYOUT.get(fmt), poll_ms=post.get("mouse_poll_ms"))


class Lab:
    def __init__(self, cfg):
        self.cfg = cfg
        self.last = {}
        self.totals = {}
        self.sizes = set()
        self.samples = self.offline = self.resets = self.buttons = 0
        self.max_gap = self.last_at = 0.0

    def start(self, identity, link):
        if (identity.get("proto") != codec.PROTO_VERSION or identity.get("firmware") != codec.FIRMWARE_VERSION
                or self.cfg.expected_build() and identity.get("build") != self.cfg.expected_build()):
            raise ValueError("Board version or build does not match the client profile.")
        self.before = link.read_selftest(timeout_ms=300) or {}

    def observe(self, elapsed, stats):
        if stats.get("state") != 0 or stats.get("trigger_on") is not False:
            raise ValueError("Hardware Lab requires an idle board.")
        self.max_gap = max(self.max_gap, elapsed - self.last_at)
        self.samples += 1
        self.offline += int(stats.get("mouse_ready") is False)
        if stats.get("mouse_len"):
            self.sizes.add(stats["mouse_len"])
        self.buttons |= stats.get("physical_buttons", 0) & 31
        if self.last:
            # At most 10000 physical reports per second. Reject discontinuities,
            # including resets of the 16-bit counters, instead of adding 65536.
            deltas = {key: ((stats[key] - self.last[key]) & 65535 if key in ("reports", "dropped")
                            else stats[key] - self.last[key])
                      for key in _COUNTERS if key in self.last and key in stats}
            if any(not 0 <= value <= 10000 * (elapsed - self.last_at) + 10 for value in deltas.values()):
                self.resets += 1
            else:
                for key, value in deltas.items():
                    self.totals[key] = self.totals.get(key, 0) + value
        self.last_at, self.last = elapsed, stats

    def finish(self, link):
        self.post = link.read_selftest(timeout_ms=300) or {}

    def report(self, seconds):
        mouse = layout(self.post, self.last, self.cfg.get("mouse_report_len"))
        alerts = [key for key, value in self.totals.items() if key not in ("wheel_events", "reports") and value]
        if self.resets:
            alerts.append("counter-discontinuity")
        if self.offline:
            alerts.append("mouse-offline")
        if mouse["status"] not in ("consistent", "length-only"):
            alerts.append(mouse["status"])
        for key in ("safe_boot", "eeprom_fault", "host_recovery_pending"):
            if self.post.get(key):
                alerts.append(key)
        buttons = {k: self.post[k] - self.before[k] for k in ("quick_edges", "long_holds")
                   if k in self.before and k in self.post and self.before[k] <= self.post[k] and not self.resets}
        if any(self.post.get(k) == 65535 for k in ("quick_edges", "long_holds")):
            alerts.append("button-counter-saturated")
        bridge = {}
        for key in _BRIDGE:
            if key not in self.post or key not in self.before or self.resets:
                continue
            end = self.post[key]
            if end < self.before[key] or end == (255 if key in _BRIDGE[-2:] else 65535):
                alerts.append(key + "-unreliable")
                continue
            bridge[key] = end - self.before[key]
            if key in ("poll_errors", "policy_reports") and bridge[key]:
                alerts.append(key)
        return dict(kind="pupue-hardware-lab", bridge_deltas=bridge, schema_version=1, pupue_version=__version__,
                    duration_s=seconds, samples=self.samples, max_status_gap_ms=round(self.max_gap * 1000, 2),
                    firmware=self.last.get("firmware"), protocol=self.last.get("proto"),
                    mouse=mouse, sizes=sorted(self.sizes),
                    offline_samples=self.offline if "mouse_ready" in self.last else None,
                    observed_button_count=self.buttons.bit_count() if "physical_buttons" in self.last else None,
                    button_events=buttons, usb_counters_available="usb_disconnects" in self.last,
                    counters=self.totals, resets=self.resets, alerts=alerts,
                    activity_observed=bool(self.totals.get("reports")),
                    controller={key: self.post[key] for key in EXTENDED if key in self.post},
                    resources={key: self.last[key] for key in ("min_free_ram_bytes", "static_ram_bytes",
                               "flash_bytes", "eeprom_generation", "reset_flags") if key in self.last},
                    power=None)


def run(cfg, seconds, voltage=None, *, link=None, folder=None):
    lab = Lab(cfg)
    folder = Path(folder) if folder else diagnostics.report_folder() / "lab"
    folder.mkdir(exist_ok=True, parents=True)
    name = folder / f"lab-{datetime.now():%Y%m%d-%H%M%S-%f}.json"
    health = name.with_suffix(".csv")
    power_diagnostics.record_health(health, seconds, link=link if link is not None else RawHidLink(cfg), observer=lab)
    result = lab.report(seconds)
    if voltage and not result["usb_counters_available"]:
        result["alerts"].append("voltage-needs-usb-counters")
    elif voltage:
        result["power"] = power_diagnostics.compare_power(voltage, health)
        if result["power"]["below_limit_samples"]:
            result["alerts"].append("voltage-below-limit")
    config._replace_file(name, json.dumps(result, indent=2, allow_nan=False).encode("ascii"))
    print(json.dumps(result, allow_nan=False))
    print("Hardware Lab:", name)
    return 1 if result["alerts"] else 0
