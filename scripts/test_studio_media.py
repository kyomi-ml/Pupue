"""Independent decode of Silune's synthetic test pattern. No capture, audio output or GUI."""
import argparse
import cmath
import json
import math
import os
import struct
import subprocess
import tempfile
from threading import Timer
from array import array
from pathlib import Path


def test_worker(executable, gpu=None, encoder="software", fps=30):
    with tempfile.TemporaryDirectory(prefix="silune-media-") as work:
        movie = Path(work) / "Lab media.mp4"
        request = {"version": 1, "seq": 1, "body": {
            "command": "reference", "path": str(movie), "seconds": 6,
            "video": {"width": 640, "height": 360, "kbps": 3000,
                      "fps": 30, "encoder": "software"}}}
        if gpu is not None:
            request["body"]["gpu"] = gpu["card"]
            request["body"]["video"] = {"width": 1920, "height": 1080, "kbps": 20000,
                                        "fps": fps, "encoder": encoder}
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
        if gpu is not None:
            backend = messages[0]["body"]["encoder"]
            assert gpu["name"] in backend, (backend, gpu["name"])
            print(f"PASS {backend} at 1080p{fps} ({encoder})")
        assert messages[-1]["body"]["stats"]["frames"] == 6 * fps
        assert not movie.with_suffix(".mp4.partial").exists()
        assert not (Path(work) / "config.json").exists(), "Lab wrote the device profile"
        test_pattern(movie, 6, fps)
        test_audio(movie, 6, 3, fps)
        if gpu is None:
            shifted_timeline(movie)


def test_ram_replay(executable):
    """Send an older disk profile and verify the actual installed worker in isolation."""
    with tempfile.TemporaryDirectory(prefix="silune-ram-") as work:
        root = Path(work)
        # An absent destination is intentional. The buffer must start without it.
        output = root / "clips"
        scene = {"root": 1, "bindings": [], "sources": [
            {"id": 2, "name": "Lab", "media": {"kind": "color", "rgb": 0x9ACF94}}],
            "scenes": [{"id": 1, "name": "Lab", "layers": [
                {"id": 3, "item": {"kind": "source", "id": 2},
                 "pose": {"fit": "stretch"}, "group": None, "hidden": False, "locked": False}]}]}
        settings = {"video": {"width": 640, "height": 360, "kbps": 3000,
                              "fps": 30, "encoder": "software"},
                    "scene": scene, "target": None, "sources": [], "cursor": False,
                    "headphones": None}
        env = dict(os.environ, PUPUE_DATA_DIR=work, PUPUE_APP_DIR=work,
                   SILUNE_QUIET="1", TEMP=work, TMP=work)
        with subprocess.Popen([str(executable.resolve()), "--studio-worker-v1"], cwd=work, env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              creationflags=subprocess.CREATE_NO_WINDOW) as child:
            timer = Timer(65, child.kill)
            timer.start()

            def send(seq, command, **fields):
                data = json.dumps({"version": 1, "seq": seq,
                                   "body": {"command": command, **fields}}).encode()
                child.stdin.write(struct.pack("<I", len(data)) + data)
                child.stdin.flush()

            try:
                send(1, "buffered", path=str(output / "session.mp4"), settings=settings,
                     options={"seconds": 15, "storage": "ssd", "also_record": False})
                clips = []
                sent = 0
                stopping = False
                while True:
                    head = child.stdout.read(4)
                    assert len(head) == 4, "Replay worker exited early"
                    length, = struct.unpack("<I", head)
                    assert 0 < length <= 65536
                    message = json.loads(child.stdout.read(length))
                    assert message["version"] == 1
                    body = message["body"]
                    event = body["event"]
                    if event == "started":
                        assert message["seq"] == 1 and not output.exists()
                    elif event == "state":
                        stats = body["stats"]
                        assert stats["written_bytes"] == 0
                        if not sent:
                            assert not output.exists(), "Replay-only mode used a disk cache"
                        if stats["replay_ms"] < 15000:
                            continue
                        assert stats["replay_ms"] == 15000 and stats["replay_bytes"] > 0
                        if sent < 2 and sent == len(clips) and stats["elapsed_ms"] >= 17500 + sent * 4500:
                            sent += 1
                            send(sent + 1, "clip", seconds=15, path=str(output / f"clip{sent}.mp4"))
                        elif len(clips) == 2 and stats["elapsed_ms"] > clips[-1]["end_ms"] + 1500 and not stopping:
                            send(4, "stop")
                            stopping = True
                    elif event == "clip_saved":
                        clip = body["clip"]
                        assert message["seq"] == len(clips) + 2 and not clip["warning"]
                        assert 15000 <= clip["end_ms"] - clip["start_ms"] <= 17000
                        assert Path(clip["path"]) == output / f"clip{len(clips) + 1}.mp4"
                        clips.append(clip)
                    elif event == "ended":
                        assert stopping and message["seq"] == 4 and not body["warning"]
                        break
                    else:
                        raise AssertionError(body)
                assert child.wait(timeout=10) == 0
            finally:
                timer.cancel()
                if child.poll() is None:
                    child.kill()
        assert clips[0]["start_ms"] < clips[1]["start_ms"] < clips[0]["end_ms"] < clips[1]["end_ms"]
        assert {file.name for file in output.iterdir()} == {
            f"clip{n}.mp4{suffix}" for n in (1, 2) for suffix in ("", ".silune.json")}
        for clip in clips:
            decoded = decode(clip["path"], ["-map", "0:v:0", "-vf", "scale=1:1",
                                            "-fps_mode", "passthrough", "-pix_fmt", "gray", "-f", "rawvideo"])
            assert len(decoded) == clip["frames"] and min(decoded) > 40
        print("PASS RAM-only replay, legacy profile, delayed folder creation and two decoded overlapping clips")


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


def timeline(movie, duration, fps, inputs):
    # Packet timestamps on one clock, with no reset of stream origins.
    # The reference encoder emits one access unit per picture and 1024
    # samples per AAC packet. Bound the total drift, not only adjacent gaps.
    tracks = inputs + 1 if inputs > 1 else inputs
    command = [os.environ.get("FFMPEG", "ffmpeg"), "-nostdin", "-hide_banner",
               "-loglevel", "error", "-xerror", "-copyts", "-i", str(movie),
               "-map", "0:v:0", "-map", "0:a?", "-c", "copy", "-f", "framecrc", "-"]
    clocks = {}
    counts = [0] * (1 + tracks)
    origins = [0.] * len(counts)
    previous = [None] * len(counts)
    with subprocess.Popen(command, stdout=subprocess.PIPE) as child:
        timer = Timer(240, child.kill)
        timer.start()
        try:
            for line in child.stdout:
                if line.startswith(b"#tb "):
                    stream, unit = line[4:].split(b":")
                    num, den = map(int, unit.split(b"/"))
                    clocks[int(stream)] = num / den
                elif not line.startswith(b"#") and line.strip():
                    stream, dts, pts = map(int, line.split(b",", 3)[:3])
                    assert stream < len(counts), "Unexpected media track"
                    stamp = pts * clocks[stream]
                    if previous[stream] is None:
                        origins[stream] = stamp
                    else:
                        old_dts, old_pts = previous[stream]
                        assert dts > old_dts and pts > old_pts, (stream, counts[stream], dts, pts)
                    expected = counts[stream] * (1024 / 48000 if stream else 1 / fps)
                    drift = stamp - origins[stream] - expected
                    assert abs(drift) <= clocks[stream] + 1e-8, (stream, counts[stream], drift)
                    previous[stream] = (dts, pts)
                    counts[stream] += 1
            assert child.wait() == 0, "Timestamp inspection failed or timed out"
        finally:
            timer.cancel()
            if child.poll() is None:
                child.kill()
    assert counts[0] == fps * duration, counts
    for packets in counts[1:]:
        assert packets > 0 and abs(packets * 1024 - 48000 * duration) <= 1024, counts
    offsets = [(start - origins[0]) * 48000 for start in origins[1:]]
    assert all(abs(offset) <= 1920 for offset in offsets), ("A/V origin offset", offsets)
    print(f"PASS monotonic packet clocks {counts}, A/V origins in samples {offsets}")
    return offsets


def shifted_timeline(movie):
    # Same packets, different video PTS. A raw frame/PCM check alone misses this.
    shifted = movie.with_name("Offset test.mp4")
    subprocess.run([os.environ.get("FFMPEG", "ffmpeg"), "-nostdin", "-v", "error",
                    "-xerror", "-itsoffset", "0.100", "-i", str(movie), "-i", str(movie),
                    "-map", "0:v:0", "-map", "1:a", "-c", "copy", str(shifted)],
                   check=True, timeout=30)
    try:
        timeline(shifted, 6, 30, 3)
    except AssertionError as error:
        if error.args[0][0] != "A/V origin offset":
            raise
        print("PASS rejected video delayed by 100 ms")
    else:
        raise AssertionError("Undetected video delay")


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


def audio_windows(movie, track, duration):
    # Decode the entire stream to verify duration. Retain only the three
    # windows used for synchronisation and frequency checks, even for an hour.
    seconds = sorted({0, duration // 2, duration-1})
    windows = {s: bytearray() for s in seconds}
    command = [os.environ.get("FFMPEG", "ffmpeg"), "-nostdin", "-hide_banner",
               "-loglevel", "error", "-xerror", "-i", str(movie),
               "-map", f"0:a:{track}", "-f", "s16le", "-ac", "1", "-"]
    pos = 0
    with subprocess.Popen(command, stdout=subprocess.PIPE) as child:
        timer = Timer(600, child.kill)
        timer.start()
        try:
            while chunk := child.stdout.read(65536):
                for second in seconds:
                    center = second * 96000
                    left = max(pos, center - 3840)
                    right = min(pos + len(chunk), center + 3842)
                    if left < right:
                        windows[second].extend(chunk[left-pos:right-pos])
                pos += len(chunk)
            assert child.wait() == 0, "Audio decode failed or timed out"
        finally:
            timer.cancel()
            if child.poll() is None:
                child.kill()
    assert pos % 2 == 0 and abs(pos // 2 - 48000*duration) <= 1024, (track, pos // 2)
    return pos // 2, windows


def test_audio(movie, duration, inputs, fps=None):
    offsets = timeline(movie, duration, fps, inputs) if fps else None
    if not inputs:
        return
    frequencies = [400 + index * 200 for index in range(inputs)]
    tracks = inputs + 1 if inputs > 1 else 1
    max_error = 0
    for track in range(tracks):
        count, windows = audio_windows(movie, track, duration)
        for second, raw in windows.items():
            pcm = array("h", raw)
            start = 1920 if second else 0
            assert len(pcm) == start + 1921
            onset = next(index for index, value in enumerate(pcm) if abs(value) > 700)
            max_error = max(max_error, abs(onset - start + (offsets[track] if offsets else 0)))
            if second > 0:
                bins = [spectrum(pcm[start:start + 960], hz) for hz in frequencies]
                for i, energy in enumerate(bins):
                    active = (track in (0, i+1))
                    assert (energy > 400 if active else energy < 100), (track, second, i, energy)
        print(f"PASS track {track}: {count} samples, isolated impulses")
    print(f"PASS maximum onset error {max_error / 48:.2f} ms")
    assert max_error <= 1920


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("movie", type=Path, nargs="?")
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--replay", action="store_true", help="Check RAM replay on worker versions 1.0.5 and newer")
    parser.add_argument("--fps", default=60, type=int)
    parser.add_argument("--duration", default=6, type=int)
    parser.add_argument("--inputs", default=3, type=int)
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--adapter", type=int, help="Verify a hardware worker using an explicit bench101 adapter")
    parser.add_argument("--bench", type=Path, default=Path("target/release/examples/bench101.exe"))
    parser.add_argument("--encoder", choices=("hardware", "hevc", "hevc_hdr", "av1"))
    args = parser.parse_args()
    if args.replay:
        if not args.worker or args.encoder or args.adapter is not None:
            parser.error("--replay requires --worker with the software encoder")
        test_ram_replay(args.worker)
        raise SystemExit(0)
    if args.encoder or args.adapter is not None:
        if not (args.worker and args.encoder and args.adapter is not None):
            parser.error("Provide --worker, --adapter and --encoder together")
        cards = json.loads(subprocess.check_output([args.bench, "cards"], timeout=15))
        if not 0 <= args.adapter < len(cards):
            parser.error("Unknown adapter index")
        test_worker(args.worker, cards[args.adapter], args.encoder, args.fps)
        raise SystemExit(0)
    if args.worker:
        test_worker(args.worker)
        raise SystemExit(0)
    if args.movie is None:
        parser.error("Provide a movie or --worker Silune.exe")
    (test_window if args.window else test_pattern)(args.movie, args.duration, args.fps)
    test_audio(args.movie, args.duration, args.inputs, args.fps)
