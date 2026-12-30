"""Verify short recording lifetimes with real workers and synthetic colour cards."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time


def verify(ffmpeg, path, row):
    """Decode every frame and check the card expected for this cycle."""
    run = subprocess.run(
        [ffmpeg, "-nostdin", "-hide_banner", "-xerror", "-threads", "1",
         "-i", path, "-map", "0:v:0", "-filter_threads", "1", "-vf", "scale=4:4:flags=area",
         "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-threads", "1",
         "-f", "rawvideo", "-"],
        capture_output=True, timeout=30, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    info = run.stderr.decode("utf8", "replace").split("Stream mapping:")[0]
    streams = [s for s in info.splitlines() if "Stream #0:" in s]
    if run.returncode or len(streams) != 1 or not re.search(
        r"Video: h264\b.*\b320x180\b", streams[0]
    ):
        raise RuntimeError(f"{path.name}: expected a single H.264 stream\n{info}")
    raw = run.stdout
    expected = row["frames"] * 4 * 4 * 3
    if row["frames"] < 3 or len(raw) != expected:
        raise RuntimeError(f"{path.name}: {len(raw)} RGB bytes, expected {expected}")
    active = (row["cycle"] - 1) % 3
    for channel in range(3):
        values = raw[channel::3]
        if (channel == active and min(values) < 190) or (channel != active and max(values) > 65):
            raise RuntimeError(f"{path.name}: incorrect colour in channel {channel}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fixture", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("out", type=Path, help="New directory for an isolated run")
    parser.add_argument("--count", type=int, default=100)
    args = parser.parse_args()
    if not 1 <= args.count <= 100:
        parser.error("Choose 1 to 100 cycles")
    ffmpeg = shutil.which(os.environ.get("FFMPEG", "ffmpeg"))
    if not ffmpeg:
        parser.error("Set FFMPEG to the FFmpeg binary")
    fixture = args.fixture.resolve(strict=True)
    worker = args.worker.resolve(strict=True)
    root = args.out.resolve()
    root.mkdir(exist_ok=False)
    movies = root / "movies"
    trace = root / "events.jsonl"
    start = time.monotonic()
    with tempfile.TemporaryDirectory(dir=root) as work:
        # Pin the tested binary across cycles even if another build finishes.
        local = Path(work) / "Silune.exe"
        shutil.copyfile(worker, local)
        digest = hashlib.sha256(local.read_bytes()).hexdigest()
        profile = Path(work) / "profile"
        profile.mkdir()
        env = dict(os.environ, PUPUE_DATA_DIR=str(profile), TEMP=work, TMP=work,
                   LOCALAPPDATA=work, APPDATA=work)
        with trace.open("xb") as log:
            subprocess.run(
                [fixture, local, movies, str(args.count)], check=True, timeout=args.count * 26 + 10,
                cwd=work, env=env, stdout=log, creationflags=subprocess.CREATE_NO_WINDOW,
            )
    elapsed = time.monotonic() - start
    rows = [json.loads(line) for line in trace.read_bytes().splitlines()]
    if [r["cycle"] for r in rows] != list(range(args.count + 1)):
        raise RuntimeError("Missing or repeated lifecycle event")
    runs = rows[1:]
    expected = {f"{r['cycle']:03}.mp4" for r in runs}
    if {p.name for p in movies.iterdir()} != expected:
        raise RuntimeError("Missing movie, unexpected side file or incomplete recording")
    for row in runs:
        if not row["exited_pid"]:
            raise RuntimeError("Missing worker exit")
        verify(ffmpeg, movies / f"{row['cycle']:03}.mp4", row)
    summary = {
        "worker_sha256": digest, "verified_movies": len(runs),
        "exited_workers": len(runs), "cycles_seconds": round(elapsed, 2),
        "frames": sum(r["frames"] for r in runs), "missed": sum(r["missed"] for r in runs),
    }
    for key in ("host_handles", "host_private"):
        summary[key] = {"baseline": rows[0][key], "after_first": rows[1][key],
                        "max_after_exit": max(r[key] for r in runs), "after_last": rows[-1][key]}
    report = json.dumps(summary, indent=2)
    (root / "result.json").write_text(report + "\n", encoding="utf8")
    print(report)


if __name__ == "__main__":
    main()
