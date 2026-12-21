"""Offline checks for external voltage traces and passive board logging."""

import csv
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import Mock, patch

from core import power_diagnostics as power


def _write(path, columns, rows):
    with path.open("w", encoding="utf-8", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(columns)
        writer.writerows(rows)


def run(h):
    h.section("power diagnostics: timed external measurements")
    with TemporaryDirectory(prefix="pupue-power-test-") as temp:
        voltage_file = Path(temp) / "voltage.csv"
        health_file = Path(temp) / "health.csv"
        values = [(i / 10, 4.65 if i == 9 else 5.03) for i in range(31) if not 22 <= i <= 28]
        counters = [(0.8, 0, 0), (1.0, 1, 0), (1.2, 1, 0), (1.4, 1, 1), (2.1, 0, 0), (3.0, 0, 1)]
        _write(voltage_file, power._VOLTAGE_COLUMNS, values)
        _write(health_file, power._HEALTH_COLUMNS, counters)
        result = power.compare_power(voltage_file, health_file, margin_s=0.1, max_gap_s=0.12)
        low, stable, missing = result["disconnect_intervals"]
        h.eq("a measured dip coincides with the USB disconnect interval", (low["status"], low["min_volts"], low["usb_disconnects"]),
             ("low-voltage-sample", 4.65, 1))
        h.eq("a later mouse loss has voltage coverage without dipping", (stable["status"], stable["mouse_disconnects"]),
             ("no-low-sample", 1))
        h.eq("a recorder gap is visible rather than reported at normal voltage", missing["status"],
             "insufficient-voltage-coverage")
        h.eq("falling firmware counters start a new baseline", result["counter_resets"], 1)
        h.falsy("gaps in the health stream are reported separately", result["health_coverage"]["complete"])
        _write(voltage_file, power._VOLTAGE_COLUMNS, [(i / 10, 5.0) for i in range(31)])
        _write(health_file, power._HEALTH_COLUMNS, [(0, 0, 0), (3.0, 1, 0)])
        result = power.compare_power(voltage_file, health_file)
        h.eq("dense voltage samples cannot compensate for missing controller replies",
             (result["disconnect_intervals"][0]["status"], result["health_coverage"]["max_gap_s"]),
             ("insufficient-health-coverage", 3.0))
        _write(health_file, power._HEALTH_COLUMNS, [(i / 4, 0, 0) for i in range(13)])
        h.truthy("continuous passive observations cover the full comparison",
                 power.compare_power(voltage_file, health_file)["health_coverage"]["complete"])
        _write(health_file, power._HEALTH_COLUMNS, [(i / 4, 0, 0) for i in range(3)])
        h.falsy("a missing tail is visible even without any recorded disconnect",
                power.compare_power(voltage_file, health_file)["health_coverage"]["complete"])
        _write(voltage_file, power._VOLTAGE_COLUMNS, [(0, 5), (1, float("nan"))])
        h.raises("non-finite voltage is rejected", ValueError, power.compare_power, voltage_file, health_file)
        _write(voltage_file, power._VOLTAGE_COLUMNS, [(0, 5), (0, 5)])
        h.raises("a repeated timestamp is rejected", ValueError, power.compare_power, voltage_file, health_file)
        _write(voltage_file, power._VOLTAGE_COLUMNS, [(5, 5), (6, 5)])
        h.raises("disjoint time origins do not produce a comparison", ValueError, power.compare_power, voltage_file, health_file)
        _write(voltage_file, power._VOLTAGE_COLUMNS, values)
        _write(health_file, power._HEALTH_COLUMNS, [(0, -1, 0), (1, 0, 0)])
        h.raises("an invalid disconnect counter fails validation", ValueError, power.compare_power, voltage_file, health_file)

    h.section("power diagnostics: disarmed and local")
    with TemporaryDirectory(prefix="pupue-power-record-test-") as temp:
        output = Path(temp) / "health.csv"
        current = [0.0]

        def sleep(seconds):
            current[0] += seconds

        clock = SimpleNamespace(monotonic=lambda: current[0], sleep=sleep)
        link = Mock()
        link.handshake.return_value = {"ok": True}
        link.read_stats.return_value = {"trigger_on": False, "state": 0, "usb_disconnects": 1,
                                       "mouse_disconnects": 2, "private_raw_fields": "hidden"}
        with patch.object(power, "time", clock):
            h.eq("four passive status samples recorded in the bounded fixture", power.record_health(output, 1, link=link), 4)
        h.eq("the CSV exposes only health counters and timestamps", output.read_text(encoding="utf-8").splitlines()[0],
             "seconds,usb_disconnects,mouse_disconnects")
        h.eq("recording uses only connect, handshake, status read and close",
             {call[0] for call in link.mock_calls}, {"connect", "handshake", "read_stats", "close"})
        link.read_stats.return_value["trigger_on"] = True
        h.raises("an armed board is refused before a log is created", ValueError, power.record_health,
                 output.with_name("armed.csv"), 1, link=link)
        h.falsy("an armed-board log was never created", output.with_name("armed.csv").exists())
        link.read_stats.return_value["trigger_on"] = False
        h.raises("the operator's existing file is kept", FileExistsError, power.record_health, output, 1, link=link)
        sample = link.read_stats.return_value
        with patch.object(power, "time", clock):
            for name, stream in (("loss", [sample, sample] + [None] * 38),
                                 ("gap", [sample] * 30 + [None] * 3 + [sample] * 7),
                                 ("early", [sample] * 40 + [None] * 4),
                                 ("busy", [sample, dict(sample, trigger_on=True)]),
                                 ("invalid", [sample, dict(sample, mouse_disconnects=-1)])):
                link.read_stats.side_effect = stream
                partial = output.with_name(f"{name}.csv")
                h.raises(f"incomplete {name} recording is rejected", ValueError, power.record_health,
                         partial, max(1, len(stream) / 4), link=link)
                h.falsy(f"no incomplete {name} CSV is published", partial.exists())

            def slow_read(**_kwargs):
                sleep(0.01)
                return sample

            link.read_stats.side_effect = slow_read
            delayed = output.with_name("delayed.csv")
            h.eq("normal response latency does not accumulate into sampling drift",
                 power.record_health(delayed, 10, link=link), 40)
            h.eq("sample timestamps reflect the observed response time",
                 delayed.read_text(encoding="utf-8").splitlines()[-1], "9.760000,1,2")
