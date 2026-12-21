"""Screen acquisition, stall detection and recovery independent of terminal focus."""
import threading
import time

from .. import screen
from .pacing import CAPTURE_HZ, FRAME_PERIOD, RELIEF_HZ, capture_rate

CAPTURE_RETRY_S = 1.0
MAX_CAPTURE_RETRY_S = 5.0
BACKGROUND_CAPTURE_S = 1 / 30
SILENT_FRAME_REOPEN_S = 0.15


class CaptureMonitor:
    def _init_capture_monitor(self):
        self._capture_failures = self._reopens = self._gap_count = 0
        self._reopen_delay = CAPTURE_RETRY_S
        self._slow_stage, self._slow_ms, self._slow_at = "", 0.0, None
        self._slow_counts = dict(capture=0, detector=0, before_capture=0, between_ticks=0)
        self._frame_pacer = None
        self._limited_frames = 0
        self._sample_started = self._last_grab_at = self._last_grab_end = None
        self._zone_sample = None
        self._silent_ticks = 0
        self._capture_hz = capture_rate(self.cfg.get("capture_fps", CAPTURE_HZ))
        self._gap_budget_ms = max(1500 / self._capture_hz, 2 * int(self.cfg.get("poll_ms", 2)))
        self._pipeline_fault = ""
        self._longest_gap_ms = 0.0
        self._peak_frame = None
        self._last_processed = None
        self._loop_stalls = 0
        self._last_stall = None
        self._phase = "startup"
        self._intervals = [0] * 2001  # 0.1 ms bins, last bin contains all gaps >=200ms
        self._slow_60 = self._slow_120 = self._interval_count = 0
        self._last_tick = self._started_at = None
        self._watch_stop = threading.Event()
        self._watch_thread = None
        self._reset_frame_gap()

    def _start_watch(self):
        self._started_at = self._last_tick = self.clock()
        self._watch_thread = threading.Thread(target=self._watch_loop, daemon=True,
                                              name="Pupue loop health")
        self._watch_thread.start()

    def _watch_loop(self):
        # Observe only. The runtime owns HID, locks and the terminal.
        observed = None
        delay = 0.5
        while not self._watch_stop.wait(delay):
            last = self._last_tick
            now, phase = self.clock(), self._phase
            delay = 0.5
            if self.paused or last == observed:
                continue
            if now - last < 1:
                delay = min(delay, max(0.01, 1 - (now - last)))
                continue
            if self._last_tick == last:
                self._loop_stalls += 1
                observed = last
                self._last_stall = {"phase": phase, "ms": round((now - last) * 1000)}
                self._record(f"Loop stalled · {phase}")
                if self.log:
                    self.log.warning("Loop has not advanced for at least 1 s")

    def _stop_watch(self):
        self._watch_stop.set()
        if self._watch_thread:
            self._watch_thread.join(timeout=0.25)

    def capture_health(self):
        """Explain the latest slow interval without guessing its external cause."""
        backend = getattr(self.capture, "name", "closed")
        if self.paused:
            diagnosis = "paused"
        elif not self.trigger_on:
            diagnosis = "capture off"
        elif self._capture_retry_at is not None:
            diagnosis = "reopening display"
        elif self._pipeline_fault:
            diagnosis = self._pipeline_fault
        elif self._slow_at is not None and self.clock() - self._slow_at <= 5:
            label = self._slow_stage.replace("_", " ")
            diagnosis = ("slow " if self._slow_stage in ("capture", "detector") else "delay ") + label
        else:
            diagnosis = "healthy" if self._frames else "waiting for frame"
        limited = self._frame_pacer is not None and self._frame_pacer.limited
        return dict(backend=backend, capture_limited=limited, limited_frames=self._limited_frames,
                    switches=0, fallback_failures=0, fallback_timeouts=0,
                    diagnosis=diagnosis, slow_stage=self._slow_stage,
                    slow_ms=round(self._slow_ms, 3), slow_counts=self._slow_counts.copy())

    def capture_result(self):
        now = self.clock()
        age = None if self._last_processed is None else round((now - self._last_processed) * 1000, 3)
        duration = now - self._started_at if self._started_at is not None else 0
        tail = self._measurements.summary(include_p99=True).get("frame_gap")
        def percentile(level):
            if not self._interval_count:
                return None
            seen = 0
            for index, count in enumerate(self._intervals):
                seen += count
                if 100 * seen >= level * self._interval_count:
                    return index / 10
        counts = dict(intervals=self._interval_count, over_60hz_budget=self._slow_60,
                      over_120hz_budget=self._slow_120, gap_p50_ms=percentile(50),
                      gap_p95_ms=percentile(95), gap_p99_ms=percentile(99))
        return dict(frames=self._frames, errors=self._errors, duration_s=round(duration, 3), fps_limit=self._capture_hz,
                    frames_per_s=round(self._frames / duration, 2) if duration > 0 else None,
                    peak_frame=self._peak_frame, last_frame_ms=age, max_gap_ms=round(self._longest_gap_ms, 3),
                    gaps_over_100ms=self._gap_count, reopens=self._reopens, stalls=self._loop_stalls,
                    recent_gap_p99_ms=round(tail[-1], 3) if tail else None,
                    **counts, **self.capture_health(),
                    ok=bool(self._frames and age is not None and age <= 1000
                            and not self._capture_error and self._capture_retry_at is None
                            and self._errors <= self._frames // 100))

    def _reset_frame_gap(self):
        if self._frame_pacer is not None and self._last_sample is not None:
            self._frame_pacer.reset_load()
        self._last_sample = self._empty_since = self._last_grab_at = self._last_grab_end = None

    def _capture_fault(self, now, reason):
        if self._frame_pacer is not None:
            self._frame_pacer.reset_load()
        self._last_present = None
        self._zone_sample = None
        self._last_grab_end = None
        self._silent_ticks = 0
        self._report_state(False, now)
        self._errors += 1
        if not self._capture_error:
            self._record("Screen capture failed")
        self._capture_error = True
        self._pipeline_fault = "capture error"
        self._warn(reason)
        self._capture_failures += 1
        # A blocking graphics call can outlast the entire retry interval.
        now = max(now, self.clock())
        if self._capture_failures >= 3:
            self._release_capture()
            self._capture_retry_at = now + min(MAX_CAPTURE_RETRY_S, 0.25 * 2 ** min(5, self._capture_failures - 3))
            self._empty_since = None

    def _frame_processed(self, now, tick, capture_ms, detect_ms, background, started=None):
        gap = (now - self._last_sample) * 1000 if self._last_sample is not None else None
        self._measurements.observe_frame(capture_ms, detect_ms, gap)
        if gap is not None:
            if gap >= 0:
                self._intervals[min(2000, round(gap * 10))] += 1
                self._interval_count += 1
                self._slow_60 += gap > 1000 / 60
                self._slow_120 += gap > 1000 / 120
            budget = max(self._gap_budget_ms, 1500 * BACKGROUND_CAPTURE_S) if background else self._gap_budget_ms
            if self._frame_pacer is not None and self._frame_pacer.limited:
                budget = max(budget, 1500 / self._frame_pacer.relief)
            record = gap > self._longest_gap_ms
            if gap > budget or record:
                # The time between ticks includes normal waiting. Lateness is
                # measured separately against the previous grab's deadline.
                between = max(0.0, (tick - self._last_sample) * 1000)
                before = max(0.0, gap - between - capture_ms - detect_ms)
                interrupted = self._capture_error or self._empty_since is not None
                if record:
                    self._longest_gap_ms = gap
                    pacer = self._frame_pacer
                    limit = pacer.relief if pacer and pacer.limited else self._capture_hz
                    if background:
                        limit = min(limit, round(1 / BACKGROUND_CAPTURE_S))
                    late = None
                    if (not interrupted and not background and pacer and started is not None
                            and self._last_grab_at is not None):
                        late = max(0., (started - self._last_grab_at) * 1000 - 1000 / limit)
                    elapsed = None if self._started_at is None else round((now - self._started_at) * 1000)
                    self._peak_frame = dict(at_ms=elapsed, gap_ms=round(gap, 3), limit=limit,
                                            between_ticks_ms=round(between, 3), before_capture_ms=round(before, 3),
                                            capture_ms=round(capture_ms, 3), detect_ms=round(detect_ms, 3),
                                            start_late_ms=None if late is None else round(late, 3),
                                            interrupted=interrupted)
                if gap > budget and not interrupted:
                    stages = dict(capture=capture_ms, detector=detect_ms,
                                  before_capture=before, between_ticks=between)
                    self._slow_stage = max(stages, key=stages.get)
                    self._slow_ms = stages[self._slow_stage]
                    self._slow_counts[self._slow_stage] += 1
                    self._slow_at = now
            if gap > 100:
                self._gap_count += 1
                reason = " · " + self._slow_stage.replace("_", " ") if self._slow_at == now else ""
                self._record(f"Frame interval {gap:.0f} ms{reason}")
        self._last_processed = self._last_sample = now
        self._capture_failures = 0

    def _new_capture(self):
        return screen.make_capture(self.cfg.zone_px(simple=True), self.cfg.monitor(), *self.cfg.zone_offset())

    def _release_capture(self):
        if self.capture is not None:
            try:
                self.capture.close()
            except Exception:
                pass
            self.capture = None
        self._last_grab_at = self._last_grab_end = None
        self._zone_sample = None
        self._silent_ticks = 0

    def _observe_zone(self, frame, ratio):
        """Keep a tiny copy of the zone for the diagnostic magnifier."""
        if not self._diag_on:
            self._zone_sample = None
            return
        try:
            mask = self.detector.mask(frame).reshape(frame.shape[0], frame.shape[1])
            height = min(int(frame.shape[0]), 32)
            width = min(int(frame.shape[1]), 32)
            rows = []
            for y in range(height):
                row = []
                for x in range(width):
                    pixel = frame[y, x]
                    row.append((bool(mask[y, x]),
                                (int(pixel[2]), int(pixel[1]), int(pixel[0]))))
                rows.append(tuple(row))
            self._zone_sample = {"width": int(frame.shape[1]),
                                 "height": int(frame.shape[0]),
                                 "rows": tuple(rows), "ratio": ratio}
        except Exception:
            self._zone_sample = None

    def _handle_environment_change(self, event, now):
        resumed = event == "resume"
        reason = "Windows resumed from sleep" if resumed else "Display layout changed"
        self._record(reason)
        self._last_present = None
        self._release_capture()
        self._capture_failures = 0
        self._reset_frame_gap()
        # Reopen healthy displays immediately. During an outage, coalesce
        # geometry changes into the pending retry using the latest geometry.
        if resumed or self._capture_retry_at is None:
            self._capture_retry_at = now
            self._reopen_delay = CAPTURE_RETRY_S
        self._next_background_capture = 0.0

        if not self.dry_run:
            if resumed or self.cfg.get("disarm_on_resolution_change", True):
                self._resume_after_pause = False
                self._disarm(reason)
            else:
                self._report_state(False, now)
            if resumed and self.link is not None:
                self.link.close()
                self._availability.board_lost()
                self._health.lost()
                self._board_was_connected = False
                self._board_stats = {}
                self._firmware = self._protocol = None
                self._next_reconnect = now
        if resumed:
            self._environment.acknowledge_resume()
        self._say(f"{reason}. Reopening capture.")

    def _retry_capture(self, now):
        if self._capture_retry_at is None or now < self._capture_retry_at:
            return
        try:
            self.capture = self._new_capture()
        except Exception as error:
            failed_at = max(now, self.clock())
            self._capture_retry_at = failed_at + self._reopen_delay
            self._reopen_delay = min(MAX_CAPTURE_RETRY_S, 2 * self._reopen_delay)
            self._errors += 1
            self._capture_error = True
            self._warn(f"Screen capture recovery failed ({type(error).__name__})")
        else:
            self._capture_retry_at = None
            self._reopen_delay = CAPTURE_RETRY_S
            self._reopens += 1
            self._record("Screen capture reopened")

    def _capture_tick(self, now):
        background = self._background_monitoring()

        if not self.trigger_on:
            # Keep the board told "no colour" (it self-expires on TTL) and skip
            # the grab entirely.
            self._reset_frame_gap()
            self._report_state(False, now)
            return

        if not background and self._pc_gate and not self.hotkeys.is_down(self._pc_gate):
            self._reset_frame_gap()
            self._report_state(False, now)
            return

        if self.capture is None:
            return
        if background:
            deadline = self._next_background_capture
            if now < deadline:
                return
        elif (self._last_grab_end is not None and self._capture_retry_at is None
              and not self._capture_error):
            silent = now - self._last_grab_end
            if silent >= SILENT_FRAME_REOPEN_S:
                self._silent_ticks += 1
            else:
                self._silent_ticks = 0
            if self._silent_ticks >= 2:
                # Two consecutive ticks without a successful frame. Reopen at
                # once and clear the failure counter so recovery is one tick,
                # not a full second. Requiring two ticks avoids reopening on a
                # single late scheduler wakeup.
                self._capture_fault(now, f"Capture silent for {silent * 1000:.0f} ms")
                self._capture_failures = 0
                self._release_capture()
                self._capture_retry_at = max(now, self.clock())
                return
        started = self.clock()
        if self._frame_pacer is not None and not self._frame_pacer.take(started):
            return
        if background:
            if not deadline:
                deadline = now
            missed = int((now - deadline) // BACKGROUND_CAPTURE_S)
            self._next_background_capture = deadline + (missed + 1) * BACKGROUND_CAPTURE_S
        self._phase = "capture"
        capture_started = time.perf_counter()
        try:
            frame = self.capture.grab()
        except Exception as e:
            self._capture_fault(now, f"capture failed: {type(e).__name__}: {e}")
            return
        if frame is None:
            self._last_present = None
            self._report_state(False, now)
            if self._empty_since is None:
                self._empty_since = now
            elif now - self._empty_since >= 0.5:
                self._capture_fault(now, "Capture returned no frames for 500 ms")
            return
        capture_ms = (time.perf_counter() - capture_started) * 1000
        self._availability.frame(now)

        self._phase = "detector"
        detection_started = time.perf_counter()
        try:
            present, ratio = self.detector.ratio_present(frame)
        except Exception as e:
            self._errors += 1
            if not self._capture_error:
                self._record("Colour detector failed")
            self._capture_error = True
            self._measurements.observe("capture", capture_ms)
            self._pipeline_fault = "detector error"
            self._warn(f"detect failed: {type(e).__name__}: {e}")
            self._reset_frame_gap()
            self._report_state(False, now)
            return

        detect_ms = (time.perf_counter() - detection_started) * 1000
        self._frame_processed(self.clock(), now, capture_ms, detect_ms, background, started)
        if self._frame_pacer is not None:
            self._limited_frames += self._frame_pacer.limited
            self._frame_pacer.observe_read(capture_ms)
        self._empty_since = None
        self._pipeline_fault = ""
        if self._sample_started is None:
            self._sample_started = started
        # The pacer measures from the grab start; the silent-capture watchdog
        # measures from the end of a successful read so a slow read is not a stall.
        self._last_grab_at = started
        self._last_grab_end = self.clock()
        self._silent_ticks = 0
        self._observe_zone(frame, ratio)
        self._frames += 1
        if self._capture_error:
            self._record("Capture pipeline recovered")
        self._capture_error = False
        present = bool(present)

        if present != self._last_present and not background:
            self._say(
                f"colour {'present' if present else 'gone'} "
                f"(ratio {ratio:.2f})")
        self._last_present = present
        self._phase = "status"
        self._report_state(present, now, capture_started)

