"""Run terminal formatting, sizing and output on one dedicated writer thread."""
from collections import deque
from copy import copy
from threading import Condition, Thread
from time import monotonic, perf_counter

from .instruments import MouseView


class AsyncPanel:
    """One producer, one renderer, one replaceable pending frame.

    The console can stop accepting writes during a desktop transition. Never
    hold the condition across a console call or let animation frames queue up.
    """
    def __init__(self, panel):
        self._panel = panel
        self._animate = panel._animate
        self._changed = Condition()
        self._pending = None
        self._logs = deque(maxlen=150)
        self._settings = self._history = None
        self._scroll = 0
        self._mouse = MouseView()
        self._mouse_pending = False
        self._resources_requested = False
        self._resources = ("Сбор данных…", ())
        self._next_submit = 0.0
        self._interval = 1 / 30 if self._animate else 0.2
        self._background = False
        self.render_started = None
        self.slow_renders = 0
        self.max_render_ms = 0.0
        self._closing = False
        self.closed = False
        self.error = None
        self._thread = Thread(target=self._run, name="Pupue terminal", daemon=True)
        self._thread.start()

    @property
    def refresh_interval(self):
        return self._interval

    def ready_to_render(self):
        return not self._closing and not self.closed and monotonic() >= self._next_submit

    def configure(self, **options):
        if options.get("shimmer") is not None:
            self._animate = bool(options["shimmer"])
        self._settings = options

    def write_log(self, message, level="INFO"):
        with self._changed:
            self._logs.append((message, level))

    def set_history(self, samples):
        self._history = tuple(samples)[-30:]

    def set_mouse(self, observation, now, paused):
        self._mouse.update(observation, now, paused)
        self._mouse_pending = True

    def scroll(self, delta):
        with self._changed:
            self._scroll += delta

    def resource_status(self):
        self._resources_requested = True
        return self._resources[0]

    def cpu_history(self):
        self._resources_requested = True
        return self._resources[1]

    def render(self, status_lines, shortcuts, *, force=False, heading=None):
        # The producer owns the inputs. Copy mutable containers before handing
        # them to the writer. No live controller or observation reaches it.
        mouse = None
        if self._mouse_pending:
            mouse = copy(self._mouse)
            mouse._source = None
        rows = tuple(row if isinstance(row, tuple) else tuple(row) for row in status_lines)
        keys = shortcuts if isinstance(shortcuts, str) else tuple(shortcuts)
        with self._changed:
            if self._closing or self.closed:
                return False
            urgent = force or (self._pending is not None and self._pending[0])
            self._pending = (urgent, rows, keys, heading, self._settings,
                             self._history, mouse, self._resources_requested)
            self._mouse_pending = self._resources_requested = False
            self._next_submit = monotonic() + self._interval
            self._changed.notify()
        return True

    def _run(self):
        panel = self._panel
        applied = None
        try:
            while True:
                with self._changed:
                    self._changed.wait_for(lambda: self._pending is not None or self._closing)
                    if self._pending is None:
                        return
                    urgent, rows, keys, heading, options, history, mouse, resources = self._pending
                    self._pending = None
                    logs = tuple(self._logs)
                    if logs:
                        self._logs.clear()
                    scroll, self._scroll = self._scroll, 0
                self.render_started = perf_counter()
                if options is not None and options != applied:
                    panel.configure(**options)
                    applied = options
                for message, level in logs:
                    panel.write_log(message, level)
                if history is not None:
                    panel.set_history(history)
                if mouse is not None:
                    panel._mouse = mouse
                if scroll:
                    panel.scroll(scroll)
                if resources:
                    self._resources = (("Замеры приостановлены в фоне", ()) if self._background
                                       else (panel.resource_status(), panel.cpu_history()))
                panel.render(rows, keys, heading=heading, force=urgent)
                elapsed = (perf_counter() - self.render_started) * 1000
                done = monotonic()
                self.render_started = None
                self.slow_renders += elapsed > 100
                self.max_render_ms = max(self.max_render_ms, elapsed)
                if panel.closed:
                    return
                # The synchronous renderer only probes focus when animating.
                # Keep any extra probes here on the writer, never in the main loop.
                active = panel._focused
                if not panel._animate and not panel._eco and panel._focus is not None:
                    try:
                        active = panel._focus()
                    except OSError:
                        active = True
                self._background = not active
                # Use the renderer's deadline, including its reduced background
                # rate. While the writer is blocked the producer samples at most
                # once per previous interval and replaces stale state.
                with self._changed:
                    self._interval = 1.0 if self._background else panel._scheduled_interval
                    if self._pending is None:
                        self._next_submit = done + 1.0 if self._background else panel._next_render
        except Exception as exc:
            self.error = type(exc).__name__
        finally:
            self.render_started = None
            try:
                panel.close()
            finally:
                self.closed = True

    def close(self):
        # Finish the final state and restore the original console before the
        # caller returns to a menu, writes a report or opens a new session.
        with self._changed:
            self._closing = True
            self._changed.notify()
        self._thread.join()
