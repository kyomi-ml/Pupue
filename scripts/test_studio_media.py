"""Independent decode of Silune's synthetic test pattern. No capture, audio output or GUI."""
import argparse
import cmath
import json
import math
import os
import struct
import subprocess
import tempfile
from array import array
from pathlib import Path


def test_worker(executable):
    with tempfile.TemporaryDirectory(prefix="silune-media-") as work:
        movie = Path(work) / "Lab media.mp4"
        request = {"version": 1, "seq": 1, "body": {
            "command": "reference", "path": str(movie), "seconds": 6,
            "video": {"width": 640, "height": 360, "kbps": 3000,
                      "fps": 30, "encoder": "software"}}}
        data = json.dumps(request).encode()
        env = dict(os.environ, PUPUE_DATA_DIR=work, PUPUE_APP_DIR=work)
        p = subprocess.run([str(executable.resolve()), "--studio-worker-v1"],
                           input=struct.pack("<I", len(data)) + data, capture_output=True,
                           cwd=work, env=env, creationflags=subprocess.CREATE_NO_WINDOW,
                           timeout=45, check=False)
        remaining = p.stdout
        messages = []
        while remaining:
            length, = struct.unpack_from("<I", remaining)
            assert 0 < length <= 65536 and len(remaining) >= 4+length
            msg = json.loads(remaining[4:4+length])
            assert msg["version"] == 1
            messages.append(msg)
            remaining = remaining[4+length:]
        assert p.returncode == 0, (p.returncode, messages)
        assert [m["seq"] for m in messages] == [1, 1]
        assert [m["body"]["event"] for m in messages] == ["started", "saved"]
        assert Path(messages[-1]["body"]["path"]) == movie
        assert messages[-1]["body"]["stats"]["frames"] == 180
        assert not movie.with_suffix(".mp4.partial").exists()
        assert not (Path(work) / "config.json").exists(), "Lab wrote the device profile"
        test_pattern(movie, 6, 30)
        test_audio(movie, 6, 3)


def decode(video, args, seek=0):
    pre = ["-ss", str(seek)] if seek else []
    return subprocess.check_output(
        [os.environ.get("FFMPEG", "ffmpeg"), "-nostdin", "-hide_banner", "-loglevel", "error",
         "-xerror", *pre, "-i", str(video), *args, "-"],
        timeout=600
    )


def spectrum(samples, hz):
    return abs(sum(value * cmath.exp(-2j * math.pi * hz * i / 48000)
                   for i, value in enumerate(samples))) / len(samples)


def test_pattern(movie, duration, fps):
    # Scale the top eighth to 32 luma samples, one per frame ID bit. Decode
    # every picture so duplicated, reordered and missing frames fail the test.
    ids = decode(movie, ["-map", "0:v:0", "-vf", "crop=iw:ih/8:0:0,scale=32:1:flags=neighbor",
                         "-fps_mode", "passthrough", "-pix_fmt", "gray", "-f", "rawvideo"])
    expected = fps * duration
    assert len(ids) == expected * 32, (len(ids) // 32, expected)
    for i in range(expected):
        value = sum((x > 128) << j for j, x in enumerate(ids[32*i:32*i+32]))
        assert i == value, (i, value)
    print(f"PASS {expected} unique frames in presentation order")


def test_window(movie, duration, fps):
    # Check every frame, including the first after a random-access seek.
    frame_bytes = 32 * 18 * 3
    for pos in [0, duration // 2, max(0, duration - 2)]:
        args = ["-map", "0:v:0", "-vf", "scale=32:18:flags=neighbor",
                "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo"]
        if pos:
            args = ["-t", "1", *args]
        raw = decode(movie, args, seek=pos)
        expected = fps * (1 if pos else duration)
        assert len(raw) == frame_bytes * expected, (len(raw) / frame_bytes, expected)
        edges = set()
        for i in range(0, len(raw), frame_bytes):
            for dx, rgb in enumerate([(208,48,48),(48,208,48),(48,48,208),(238,238,238)]):
                offset = i + (32*4 + dx*8 + 4)*3
                pixel = raw[offset:offset+3]
                assert max(abs(x-y) for x,y in zip(pixel, rgb)) < 22, (i, dx, list(pixel))
            line = raw[i+32*3*13:i+32*3*14:3]
            edges.add(min(range(len(line)), key=line.__getitem__))
        assert len(edges) >= min(6, fps), (pos, len(edges))
    print(f"PASS {duration*fps} frames, colour bars, motion, two seek positions")


def test_audio(movie, duration, inputs):
    if not inputs:
        return
    frequencies = [400 + index * 200 for index in range(inputs)]
    tracks = inputs + 1 if inputs > 1 else 1
    max_error = 0
    for track in range(tracks):
        pcm = array("h", decode(movie, ["-map", f"0:a:{track}", "-f", "s16le", "-ac", "1"]))
        assert abs(len(pcm) - 48000*duration) <= 1024
        for second in sorted({0, duration // 2, duration-1}):
            start = second * 48000
            window = max(0, start - 1920)
            onset = next(index for index in range(window, start + 1921)
                         if abs(pcm[index]) > 700)
            max_error = max(max_error, abs(onset - start))
            if second > 0:
                bins = [spectrum(pcm[start:start + 960], hz) for hz in frequencies]
                for i, energy in enumerate(bins):
                    active = (track in (0, i+1))
                    assert (energy > 400 if active else energy < 100), (track, second, i, energy)
        print(f"PASS track {track}: {len(pcm)} samples, isolated impulses")
    print(f"PASS maximum onset error {max_error / 48:.2f} ms")
    assert max_error <= 1920


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("movie", type=Path, nargs="?")
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--fps", default=60, type=int)
    parser.add_argument("--duration", default=6, type=int)
    parser.add_argument("--inputs", default=3, type=int)
    parser.add_argument("--window", action="store_true")
    args = parser.parse_args()
    if args.worker:
        test_worker(args.worker)
        raise SystemExit(0)
    if args.movie is None:
        parser.error("Provide a movie or --worker Silune.exe")
    (test_window if args.window else test_pattern)(args.movie, args.duration, args.fps)
    test_audio(args.movie, args.duration, args.inputs)
