"""Independent loopback receiver for Silune's native Rust broadcast example."""
import argparse
import json
import os
import socket
import subprocess
import tempfile
import time
from array import array
from pathlib import Path

from test_studio_media import decode, spectrum, test_audio, test_pattern

FFMPEG = os.environ.get("FFMPEG", "ffmpeg")
FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def receiver(path, proto, port, encrypted, seconds):
    if proto == "srt":
        url = f"srt://127.0.0.1:{port}?mode=listener&latency=120000&timeout=15000000"
        if encrypted:
            url += "&pbkeylen=32&passphrase=local-test-only"
        options = ["-i", url]
    else:
        url = f"rtmp://127.0.0.1:{port}/live/fixture"
        options = ["-listen", "1", "-timeout", "15", "-i", url]
    limit = ["-t", str(seconds)] if seconds else []
    with path.with_suffix(".log").open("xb") as log:
        return subprocess.Popen(
            [FFMPEG, "-hide_banner", "-nostdin", "-loglevel", "info", "-analyzeduration",
             "750000", "-probesize", "500000", *options, *limit, "-c", "copy", str(path)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log, creationflags=FLAGS)


def inspect(path, audio):
    assert path.is_file(), f"No output from {path.stem}. See receiver log"
    # Decode all streams independently, then check frame IDs and actual mix content.
    p = subprocess.run([FFMPEG, "-nostdin", "-hide_banner", "-xerror", "-i", str(path),
                        "-map", "0", "-f", "null", "-"], capture_output=True,
                       check=True, timeout=90, creationflags=FLAGS)
    info = p.stderr.decode("utf-8", errors="replace").split("Stream mapping:")[0]
    assert info.count("Audio:") == int(audio) and "Video: h264" in info, info
    raw = decode(path, ["-map", "0:v:0", "-vf", "crop=iw:ih/8:0:0,scale=32:1:flags=neighbor",
                        "-fps_mode", "passthrough", "-pix_fmt", "gray", "-f", "rawvideo"])
    frames = [sum((v > 128) << j for j, v in enumerate(raw[i:i + 32]))
              for i in range(0, len(raw), 32)]
    assert len(frames) >= 55, len(frames)
    assert frames == list(range(frames[0], frames[-1] + 1)), frames[:40]
    if audio:
        pcm = array("h", decode(path, ["-map", "0:a:0", "-f", "s16le", "-ac", "1"]))
        start = next(i for i, v in enumerate(pcm) if abs(v) > 800)
        levels = [spectrum(pcm[start:start + 900], hz) for hz in [400, 600, 800]]
        assert min(levels) > 330, levels
    print(f"PASS {path.name} · IDs {frames[0]}..{frames[-1]} in order · {int(audio)} AAC")
    return frames[0], frames[-1]


def terminate(child):
    if child is not None and child.poll() is None:
        child.kill()
        child.wait(timeout=10)


def run(opt, root):
    proto = opt.protocol
    with socket.socket(type=socket.SOCK_DGRAM if proto == "srt" else socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    ext = "ts" if proto == "srt" else "flv"
    duration = 52 if opt.outage else 8
    movie = root / "master.mp4"
    a, b = [root / f"{n}.{ext}" for n in ["first", "second"]]
    options = [k for k in ["extra", "hardware", "mute", "encrypted", "early"] if getattr(opt, k)]
    client = listener = None
    try:
        listener = receiver(a, proto, port, opt.encrypted, 4 if opt.outage else None)
        time.sleep(0.35)
        assert listener.poll() is None, "Receiver unavailable"
        with (root / "trace.jsonl").open("xb") as trace:
            client = subprocess.Popen(
                [str(opt.sender), str(movie), proto, str(port), str(duration), *options],
                stdin=subprocess.DEVNULL, stdout=trace, creationflags=FLAGS)
            if opt.outage:
                listener.wait(timeout=15)
                down = time.monotonic()
                if client.poll() is not None:
                    raise RuntimeError("Sender exited before outage")
                time.sleep(30)
                listener = receiver(b, proto, port, opt.encrypted, None)
                print(f"Receiver down for {time.monotonic() - down:.2f} seconds")
            assert client.wait(timeout=duration + 30) == 0, "Sender failed"
        listener.wait(timeout=18)
    finally:
        terminate(client)
        terminate(listener)
    rows = (root / "trace.jsonl").read_text(encoding="utf-8")
    assert not any(word in rows for word in ["fixture", "local-test-only", "127.0.0.1"])
    events = [json.loads(row) for row in rows.splitlines()]
    assert len(events) == duration
    assert all(not e["live"] or e["live"]["backlog"] <= 8 * 1024 * 1024 for e in events)
    last = events[-2 if opt.early else -1]["live"]
    print(last)
    test_pattern(movie, duration, 30)
    test_audio(movie, duration, 3, 30)
    assert last["state"] == "live" and last["frames"] > 60, last
    assert last["audio"] != opt.mute and last["separate"] == opt.extra
    assert last["encrypted"] == opt.encrypted
    if opt.early:
        assert events[-1]["live"] is None
    _, before = inspect(a, not opt.mute)
    if opt.outage:
        assert last["retries"] > 0
        after, _ = inspect(b, not opt.mute)
        assert after - before > 29 * 30, (before, after)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("sender", type=Path)
    parser.add_argument("protocol", choices=["rtmp", "srt"])
    parser.add_argument("--out", type=Path)
    for switch in ["hardware", "extra", "encrypted", "mute", "outage", "early"]:
        parser.add_argument("--" + switch, action="store_true")
    args = parser.parse_args()
    if args.encrypted and args.protocol != "srt":
        parser.error("--encrypted requires srt")
    if args.out:
        args.out.mkdir(exist_ok=False)
        run(args, args.out)
    else:
        with tempfile.TemporaryDirectory(prefix="silune-stream-") as folder:
            run(args, Path(folder))
