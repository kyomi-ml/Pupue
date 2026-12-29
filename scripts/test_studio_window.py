"""Decode and check a long WGC fixture with bounded memory. Supply the actual accepted frame count."""
import argparse
import json
import os
from pathlib import Path
import subprocess
from collections import Counter


def check(movie, frames, fps, silent):
    info = json.loads(movie.with_name(movie.name + ".silune.json").read_text(encoding="utf-8"))
    seconds = (info["end_ticks"] - info["start_ticks"]) / 10_000_000
    base = [os.environ.get("FFMPEG","ffmpeg"), "-nostdin", "-v", "error", "-xerror", "-threads", "3"]
    expected = [(208,48,48),(48,208,48),(48,48,208),(238,238,238)]
    size = 32 * 18 * 3
    for start in [0, int(seconds // 2), max(0, int(seconds - 2))]:
        command = base + (["-ss",str(start)] if start else []) + ["-i",str(movie)]
        if start:
            command.extend(["-t", "1"])
        command.extend(["-map","0:v:0","-vf","scale=32:18:flags=neighbor","-fps_mode",
                        "passthrough","-enc_time_base","demux","-pix_fmt","rgb24","-f","rawvideo","-"])
        changes = Counter()
        n = 0
        with subprocess.Popen(command, stdout=subprocess.PIPE) as proc:
            try:
                while block := proc.stdout.read(size):
                    assert len(block) == size
                    for dx, rgb in enumerate(expected):
                        offset = (32*4 + dx*8 + 4)*3
                        pixel = block[offset:offset+3]
                        assert max(abs(x-y) for x,y in zip(pixel, rgb)) < 22, (n, dx, list(pixel))
                    line = block[32*3*13:32*3*14:3]
                    changes[min(range(len(line)), key=line.__getitem__)] += 1
                    n += 1
            finally:
                proc.stdout.close()
            assert proc.wait(30) == 0
        assert (n == frames if not start else 0 < n <= fps + 1), (start, n, frames)
        assert len(changes) >= min(6, fps), (start, changes)
    if silent:
        samples = 0
        with subprocess.Popen(base + ["-i",str(movie),"-map","0:a:0","-ac","1","-ar","48000",
                                      "-f","s16le","-"], stdout=subprocess.PIPE) as proc:
            try:
                while block := proc.stdout.read(65536):
                    assert not block.strip(b"\x00"), "expected a silent process"
                    samples += len(block)//2
            finally:
                proc.stdout.close()
            assert proc.wait(30) == 0
        assert abs(samples - 48000*seconds) < 2049, (samples, seconds)
    print(f"PASS {movie.name} {frames} decoded frames, seek, motion, colour bars, "
          f"{seconds:.3f}s, {frames/seconds:.2f} actual fps, silent AAC checked={silent}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("movie",type=Path)
    parser.add_argument("frames",type=int)
    parser.add_argument("--fps",type=int,default=60)
    parser.add_argument("--silent",action="store_true")
    args = parser.parse_args()
    check(args.movie, args.frames, args.fps, args.silent)
