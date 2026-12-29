"""Verify the RGB bars from 'host snapshot' and 'host crop' without playback."""
import os
import struct
import subprocess
import sys
from pathlib import Path


def check(path, switch=False):
    png = path.suffix.lower() == ".png"
    still = png or path.suffix.lower() == ".jpg"
    if png:
        with path.open("rb") as file:
            header = file.read(24)
        assert header[:8] == b"\x89PNG\r\n\x1a\n"
        assert struct.unpack_from(">II", header, 16) == (156, 88)
    # Downsample the entire movie. A full window or wrong edge will turn
    # either outer column red/grey instead of the selected green/blue pair.
    args = [os.environ["FFMPEG"], "-hide_banner", "-loglevel", "error", "-xerror",
            "-i", str(path), "-an", "-frames:v", "240", "-vf", "scale=32:18:flags=area",
            "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"]
    pixels = subprocess.check_output(args, timeout=30, creationflags=subprocess.CREATE_NO_WINDOW)
    stride = 32 * 18 * 3
    count, remainder = divmod(len(pixels), stride)
    assert remainder == 0
    assert (count == 1 if still else 115 <= count < 165), count
    states = []
    for frame in range(count):
        if switch:
            i = frame * stride + (7 * 32 + 15) * 3
            states.append(pixels[i + 1] > pixels[i + 2])
        for y in [1, 7, 16]:
            for x in [0, 7, 13, 18, 24, 31]:
                offset = frame * stride + (y * 32 + x) * 3
                r, g, b = pixels[offset:offset+3]
                green = states[-1] if switch else x < 16
                wanted, other = (g, b) if green else (b, g)
                assert wanted > max(r, other) + 60, (frame, x, y, r, g, b)
    if switch:
        assert states == sorted(states, reverse=True)
        assert 26 <= sum(states) <= 48
        print(f"PASS switch at frame {sum(states)} with no stray frames")
    print(f"PASS {path.suffix} {count} cropped frames, both outer bars excluded")


if __name__ == "__main__":
    assert len(sys.argv) > 1
    switch = sys.argv[1] == "--switch"
    for item in sys.argv[2 if switch else 1:]:
        check(Path(item), switch)
