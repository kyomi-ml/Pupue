"""Shared session status, periodic controller observations and local diagnostics."""

from collections import deque
from copy import deepcopy
from dataclasses import dataclass
from threading import Thread

from .. import diagnostics
from ..hidlink import confirm_stop
from ..release import background_checks


MOUSE_STATUS_S = 0.25
STATUS_INTERVAL_S = 1.0
STATUS_MISSES = 3
_COMPARING = (("Comparison", "Сравниваю отчёты…", "muted"),)


class _ReportJob(Thread):
    """One explicit operation, with no reference to the running session or terminal."""
    def __init__(self, payload=None):
        super().__init__(name="Pupue report", daemon=False)
        self.payload = payload
        self.saving = payload is not None
        self.result = ("Could not save report" if self.saving else
                       [("Comparison", "Не удалось прочитать отчёты", "warn")])

    def run(self):
        try:
            with background_checks():
                if self.saving:
                    output = diagnostics.save_report(*self.payload)
                    self.result = f"Saved {output.name}"
                else:
                    self.result = diagnostics.compare_recent_reports()
        except ValueError as exc:
            if not self.saving and str(exc) == "Save at least two reports with [R]":
                self.result = [("Comparison", str(exc), "warn")]
        except Exception:
            # Keep the error status above. File paths and report data are private.
            pass
        finally:
            self.payload = None


@dataclass
class ConnectionHealth:
    """Lifetime counts survive handle changes, freshness is connection-specific."""

    attempts: int = 0
    replies: int = 0
    late: int = 0
    misses: int = 0
    last_reply_at: float | None = None
    connected_at: float | None = None
    verification_failed: bool = False
    retrying: bool = False

    def reconnecting(self):
        self.attempts += 1
        self.retrying = True

    def verified(self, now):
        self.connected_at = now
        self.verification_failed = self.retrying = False
        self.misses = 0

    def lost(self):
        self.connected_at = None
        self.retrying = False

    def failed_verification(self):
        self.lost()
        self.verification_failed = True

    def reply(self, now, result):
        self.replies += 1
        self.late += int(bool(result.get("late")))
        self.last_reply_at = now
        self.misses = 0

    def unstable(self, now):
        since = max((value for value in (self.connected_at, self.last_reply_at)
                     if value is not None), default=now)
        return bool(self.misses) or now - since > 2 * STATUS_INTERVAL_S

    def snapshot(self, now, link):
        age = None if self.last_reply_at is None else round(max(0, now - self.last_reply_at), 3)
        return {"reconnect_attempts": self.attempts, "replies": self.replies,
                "late_replies": self.late, "consecutive_misses": self.misses,
                "last_reply_age_s": age, "timeouts": getattr(link, "stats_timeout_count", 0),
                "sync_timeouts": getattr(link, "stats_sync_timeout_count", 0),
                "io_errors": getattr(link, "stats_io_error_count", 0)}


class HealthMonitor:
    def _init_health(self, timeline):
        self._diag_rows = []
        self._comparison_rows = None
        self._mouse_observation = None
        self._next_mouse_status = 0.0
        self._next_mouse_info = 0.0
        self._measurements = diagnostics.Measurements()
        self._availability = diagnostics.Availability()
        self._timeline = diagnostics.Timeline() if timeline is None else timeline
        self._board_was_connected = False
        self._last_status_timeout = 0
        self._report_status = ""
        self._report_job = None
        self._board_stats = {}
        self._board_stats_at = 0.0
        self._diag_at = None
        self._diag_frames = 0
        self._colour_fps = None
        self._next_diag = 0.0
        self._health = ConnectionHealth()
        self._fps_history = deque(maxlen=60)
        self._health_started_at = self.clock()

    def _session_status(self, now):
        if not self.running:
            return ("Stopped", "muted") if self._setup_done else ("Startup failed", "error")
        if not self._setup_done:
            return "Starting", "muted"
        if self.paused:
            return "Paused", "warn"
        if self.dry_run:
            return "Dry-run", "muted"
        if not self.armed:
            reason = f" · {self._disarmed_reason}" if self._disarmed_reason else ""
            return "Monitoring · controller disarmed" + reason, "warn"
        if self.link is None or not self.link.connected() or self._health.connected_at is None:
            return "Controller unavailable", "warn"
        return "Armed", "good"

    def _controller_status(self, now):
        if self.dry_run:
            return "Offline by request", "muted"
        if self._health.verification_failed:
            label, tone = "Verification failed", "error"
        elif self._health.retrying:
            label, tone = "Reconnecting", "warn"
        elif self.link is None or not self.link.connected():
            label, tone = ("Disconnected", "warn") if self._setup_done else ("Not connected", "muted")
        elif self._health.connected_at is None:
            label, tone = "Verifying", "muted"
        else:
            unstable = not self.paused and self._health.unstable(now)
            label, tone = ("Unstable", "warn") if unstable else ("Connected", "good")
            if self._firmware is not None:
                label += f" · FW {self._firmware}"
            if self._protocol is not None:
                label += f" · protocol {self._protocol}"
        if self._stop_confirmed is not None:
            label += " · STOP confirmed" if self._stop_confirmed else " · STOP unconfirmed"
            if not self._stop_confirmed:
                tone = "warn"
        return label, tone

    def _diagnostic_snapshot(self, now):
        recorder = getattr(self, "_recorder", None)
        perf = getattr(recorder, "performance", None)
        session, session_tone = self._session_status(now)
        controller, controller_tone = self._controller_status(now)
        connected = not self.dry_run and self.link is not None and self.link.connected()
        board = self._board_stats if connected and not self.paused and now - self._board_stats_at <= 2.0 else {}
        mouse = getattr(self.link, "mouse_info", None) if board.get("mouse_ready") is True else None
        stack = getattr(self.link, "peak_stack_bytes", None)
        if board and type(stack) is int and 0 < stack <= 2560:
            board = dict(board, peak_stack_bytes=stack)
        if self.paused:
            capture = "Paused"
        elif self._capture_retry_at is not None and self.running:
            capture = "Reopening display"
        else:
            capture = "Closed" if self.capture is None or not self.running else getattr(self.capture, "name", "Screen")
        profile = "Loaded" if self.cfg.source_ok else "Fallback"
        if getattr(self.cfg, "profile_restricted", False):
            profile = "Capture-only after verification failed"
        stats = perf.latest if perf else {}
        if self._peak_frame is not None and self._peak_frame is not stats.get("peak_frame"):
            stats = dict(stats, peak_frame=self._peak_frame)
        return {"session": session, "profile": profile,
                "performance": stats,
                "trend": getattr(getattr(recorder, "trend", None), "points", ()),
                "session_tone": session_tone, "controller_tone": controller_tone,
                "quality": None if self.dry_run else self._health.snapshot(now, self.link),
                "fps_history": tuple(self._fps_history),
                "elapsed_s": round(max(0, now - self._health_started_at), 1),
                "frame_health": {"gaps_over_100ms": self._gap_count, "max_gap_ms": round(self._longest_gap_ms, 3),
                                 "stalls": self._loop_stalls, "reopens": self._reopens, **self.capture_health()},
                "controller_health": getattr(self.link, "controller_health", None) if board else None,
                "bundled_image": getattr(getattr(self, "_recorder", None), "bundled_image", None),
                "controller": controller, "board": board, "capture": capture, "host_mouse": mouse,
                "availability": self._availability.snapshot(now),
                "conditions": diagnostics.report_conditions(
                    "capture-only" if self.dry_run else "usb-host", firmware=self._firmware,
                    protocol=self._protocol, capture_poll_ms=self.cfg.get("poll_ms")),
                "fps": self._colour_fps if self.running and not self.paused else 0.0,
                "frames": self._frames, "errors": self._errors}

    def _refresh_diag(self, now, print_rows=False):
        self._diag_rows = diagnostics.rows(self._diagnostic_snapshot(now), self._measurements.summary(include_p99=True))
        if getattr(self, "_zone_sample", None) is not None or self._diag_on:
            width, height = self.cfg.zone_px(simple=True)
            self._diag_rows.extend(diagnostics.zone_rows(
                getattr(self, "_zone_sample", None), width, height,
                self.cfg.zone_offset(), self.cfg.get("color", (250, 100, 250)),
                int(self.cfg.get("color_tolerance", 60))))
        if self._report_status:
            self._diag_rows.insert(0, ("Report", self._report_status, "brand"))
        if print_rows:
            diagnostics.print_rows(self._diag_rows)

    def _background_reports(self):
        from .journal import Session
        from ..ui.async_panel import AsyncPanel
        return isinstance(self.panel, AsyncPanel) and isinstance(getattr(self, "_recorder", None), Session)

    def _start_report(self, payload=None):
        job = self._report_job = _ReportJob(payload)
        try:
            job.start()
        except RuntimeError:
            self._poll_report()  # Present the default failure status on thread exhaustion.

    def _poll_report(self):
        """Only the main thread applies results, including when paused."""
        job = self._report_job
        if job is None or job.is_alive():
            return
        self._report_job = None
        if job.saving:
            self._report_status = job.result
            self._diag_rows = []
            if self._comparison_rows is _COMPARING:
                # B was pressed during the save. Read only once both files are complete.
                self._start_report()
        elif self._comparison_rows is _COMPARING:
            self._comparison_rows = job.result

    def _save_diagnostic_report(self):
        now = self.clock()
        if self._background_reports():
            self._poll_report()
            if self._report_job is None:
                snapshot = deepcopy(self._diagnostic_snapshot(now))
                self._report_status = "Сохраняю отчёт…"
                self._start_report((snapshot, self._measurements.summary(include_p99=True),
                                    self._timeline.recent(now)))
            elif self._report_job.saving:
                self._report_status = "Сохраняю отчёт…"
            else:
                self._report_status = "Сравнение ещё идёт · повторите R позже"
            self._diag_rows = []
            self._draw(force=True)
            return
        try:
            output = diagnostics.save_report(self._diagnostic_snapshot(now),
                                             self._measurements.summary(include_p99=True), self._timeline.recent(now))
        except OSError:
            self._report_status = "Could not save report"
            message = self._report_status
        else:
            self._report_status = f"Saved {output.name}"
            message = f"Report saved to {output}"
        if self.panel is None:
            self._say(message)
        self._refresh_diag(now)
        self._draw(force=True)

    def _toggle_comparison(self):
        if self._comparison_rows is not None:
            self._comparison_rows = None
        elif self._background_reports():
            self._poll_report()
            self._comparison_rows = _COMPARING
            if self._report_job is None:
                self._start_report()
        else:
            try:
                self._comparison_rows = diagnostics.compare_recent_reports()
            except (OSError, ValueError) as error:
                self._comparison_rows = [("Comparison", str(error), "warn")]
            if self.panel is None:
                diagnostics.print_rows(self._comparison_rows)
        self._draw(force=True)

    def _board_reply(self, now, result):
        self._health.reply(now, result)
        if self._mouse_observation is not None:
            self._mouse_observation.update(now, result)
        self._availability.board_reply(now, result)
        self._protocol = result.get("proto") or self._protocol
        if self._board_stats:
            for counter, label in (("usb_disconnects", "USB Host link interrupted"),
                                   ("mouse_disconnects", "Physical mouse disconnected")):
                if result.get(counter, 0) > self._board_stats.get(counter, 0):
                    self._record(label)
                    self._next_mouse_info = 0.0
        self._board_stats = result
        self._board_stats_at = now
        for key, stage in (("roundtrip_ms", "usb"), ("poll_delay_ms", "usb_poll")):
            if key in result:
                self._measurements.observe(stage, result[key])
        # Older controllers may lack USB host health bits. Absence of a field is
        # never evidence of a fault. Only act on a fresh explicit observation.
        if self.armed and result.get("trigger_on") is False:
            reason = "board disarmed"
            if result.get("usb_host_ready") is False:
                reason = "USB Host unavailable"
            elif result.get("mouse_ready") is False:
                reason = "mouse disconnected"
            self._disarm(reason)
        elif not self.armed and result.get("trigger_on") is True:
            self._stop_confirmed = confirm_stop(self.link)
            self._record("Unexpected board activation · STOP confirmed" if self._stop_confirmed
                         else "Unexpected board activation · STOP unconfirmed")
            if not self._stop_confirmed:
                self.link.close()
        if self._diag_on and "host_timeouts" in result and now >= self._next_mouse_info:
            # Optional, read-only extension. Keep the main loop nonblocking
            # even if this controller cannot return mouse metadata.
            request_info = getattr(self.link, "request_mouse_info", None)
            if request_info is not None and request_info():
                self._next_mouse_info = now + 5.0

    def _collect_diag(self, now):
        if self.paused:
            return
        request = now >= self._next_diag
        mouse_request = self._mouse_observation is not None and now >= self._next_mouse_status
        if mouse_request:
            self._next_mouse_status = now + MOUSE_STATUS_S
        result = None
        if (not self.dry_run and self._health.connected_at is not None
                and self.link is not None and self.link.connected()):
            result = self.link.poll_stats(request=request or mouse_request)
            timeouts = getattr(self.link, "stats_timeout_count", 0)
            if timeouts > self._last_status_timeout:
                self._record("Board status request timed out")
                self._health.misses += timeouts - self._last_status_timeout
            self._last_status_timeout = timeouts
            if result is not None:
                self._board_reply(now, result)
            elif self._health.misses >= STATUS_MISSES:
                self._disarm("board status timeout")
                self.link.close()
        if request:
            self._next_diag = now + STATUS_INTERVAL_S
            if self._diag_at is not None and now > self._diag_at:
                count = self._frames - self._diag_frames
                self._colour_fps = count / (now - self._diag_at)
                # Count complete intervals between grabs. A sample window can
                # otherwise straddle 61 frame starts, including both endpoints.
                if (self._frame_pacer is not None and count > 1 and self._sample_started is not None
                        and self._last_grab_at > self._sample_started):
                    intervals = count if self._sample_started < self._diag_at else count - 1
                    self._colour_fps = intervals / (self._last_grab_at - self._sample_started)
                self._fps_history.append(self._colour_fps)
            self._sample_started = (self._last_grab_at if self._diag_at is not None
                                    and self._frames > self._diag_frames else None)
            self._diag_at, self._diag_frames = now, self._frames
        if self._diag_on and (request or result is not None):
            if self._mouse_observation is None:
                self._refresh_diag(now, print_rows=request and self.panel is None)
            elif request and self.panel is None:
                diagnostics.print_rows(self._mouse_status_rows(now))
