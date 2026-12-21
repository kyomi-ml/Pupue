"""Rate limit acquisition starts, independently of USB and input polling."""

from ..config import CAPTURE_RATES, DEFAULT_CAPTURE_FPS

CAPTURE_HZ = DEFAULT_CAPTURE_FPS
FRAME_PERIOD = 1.0 / CAPTURE_HZ


def capture_rate(value):
    return value if type(value) is int and value in CAPTURE_RATES else CAPTURE_HZ


# Track the last sixteen reads in a bit mask. A single spike cannot
# change the cap and bursts spanning a block boundary are not split.
_READ_WINDOW = 16
_READ_MASK = (1 << _READ_WINDOW) - 1
RELIEF_HZ = 60


def relief_rate(fps):
    """Lower the cap under load. Very high caps keep a high relief floor."""
    return RELIEF_HZ if fps <= 120 else 120


class FramePacer:
    def __init__(self, fps=CAPTURE_HZ):
        self.deadline = None
        self.rate = CAPTURE_HZ
        self.relief = RELIEF_HZ
        self._history = self._hold = 0
        self.limited = False
        self.configure(fps)

    def configure(self, fps):
        fps = capture_rate(fps)
        if fps != self.rate:
            self.reset_load()
            if self.deadline is not None:
                self.deadline += 1.0 / fps - 1.0 / self.rate
            self.rate = fps
            self.relief = relief_rate(fps)

    def _set_limited(self, limited):
        if limited != self.limited:
            if self.deadline is not None:
                delta = 1.0 / self.relief - 1.0 / self.rate
                self.deadline += delta if limited else -delta
            self.limited = limited

    def reset_load(self):
        self._history = self._hold = 0
        self._set_limited(False)

    def observe_read(self, duration_ms):
        """Measure only screen reads, independently of terminal, input and sleep."""
        if self.rate <= RELIEF_HZ:
            return
        slow = duration_ms * self.rate >= 800  # 80% of requested period
        self._history = ((self._history << 1) | slow) & _READ_MASK
        if self.limited:
            if self._hold:
                self._hold -= 1
            if not self._hold and self._history.bit_count() <= 2:
                self._set_limited(False)
        elif slow and self._history.bit_count() >= 8:
            self._hold = _READ_WINDOW
            self._set_limited(True)

    def remaining(self, now):
        return 0.0 if self.deadline is None else max(0.0, self.deadline - now)

    def sleep_delay(self, now, poll_s, completed):
        """Yield briefly after a late success. Idle and failed ticks keep normal polling."""
        remaining = self.remaining(now)
        if remaining:
            return min(poll_s, remaining)
        return min(poll_s, 0.00025) if completed and not self.limited else poll_s

    def take(self, now):
        if self.deadline is not None and now < self.deadline:
            return False
        # A late frame never earns credit towards a second immediate grab.
        self.deadline = now + 1.0 / (self.relief if self.limited else self.rate)
        return True
