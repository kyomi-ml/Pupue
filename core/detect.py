"""RGB matching for the captured colour zone."""

import numpy as np


def _rgb_u8(frame):
    """BGRA frame -> uint8 RGB view (no float conversion on the hot path)."""
    px = frame.reshape(-1, 4)
    return px[:, 2::-1]


def _mask_rgb(rgb, color, tolerance):
    """Strict per-channel RGB box mask - the reference rule, character for
    character:

        (pixels[:, 0] > R - tol) & (pixels[:, 0] < R + tol) & ...

    Both bounds are exclusive, exactly like the reference script, so a pixel
    sitting exactly `tol` away from the target is out. ``rgb`` is the zero-copy
    view from ``_rgb_u8`` (R, G, B), so no full-frame allocation per tick.
    """
    tol = max(1, int(tolerance))     # 0 would mean "nothing can match"
    r = int(color[0])
    g = int(color[1])
    b = int(color[2])
    c0 = rgb[:, 0]
    c1 = rgb[:, 1]
    c2 = rgb[:, 2]
    return ((c0 > r - tol) & (c0 < r + tol) &
            (c1 > g - tol) & (c1 < g + tol) &
            (c2 > b - tol) & (c2 < b + tol))


class Detector:
    def __init__(self, cfg):
        self.color = np.array(cfg.get("color", [250, 100, 250]),
                              dtype=np.int16)
        self.tol = int(cfg.get("color_tolerance", 60))
        self.prev_present = False

    def mask(self, frame):
        """Boolean mask of the target colour, one entry per pixel."""
        return _mask_rgb(_rgb_u8(frame), self.color, self.tol)

    def matching_pixels(self, frame):
        """Number of pixels matching the target colour."""
        return int(np.count_nonzero(self.mask(frame)))

    def ratio_present(self, frame):
        """(present, ratio) - present means ANY pixel in the zone matched.

        ``ratio`` (share of the zone that matched) is reported by the panel
        and the diagnostics - information, never a threshold.
        """
        grid = self.mask(frame).reshape(frame.shape[0], frame.shape[1])
        matched = int(np.count_nonzero(grid))
        total = max(1, grid.size)
        return matched > 0, matched / total

    def edge_fire(self, present):
        fire = present and not self.prev_present
        self.prev_present = present
        return fire

    def reset_edge(self):
        self.prev_present = False
