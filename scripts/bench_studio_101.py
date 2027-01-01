"""Silune hardware matrix. Every profile gets an isolated, timed child process.

The only executables launched are the Rust fixture and the local FFmpeg decoder.
External frame times are optional data files, never commands or product probes.
"""
import argparse
import csv
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import time


HIDDEN = getattr(subprocess, "CREATE_NO_WINDOW", 0)
CODECS = ("hardware", "hevc", "hevc-hdr", "av1")


def external(spec):
    label, separator, source = spec.partition("=")
    if not separator or not label or len(label) > 80 or not label.isprintable():
        raise ValueError("Expected a short label followed by = and a CSV/JSON path")
    path = Path(source)
    if not path.is_file() or path.stat().st_size > 16 * 1024 * 1024:
        raise ValueError("External data must be a regular file up to 16 MiB")
    with path.open(encoding="utf-8-sig", newline="") as file:
        if path.suffix.lower() == ".json":
            data = json.load(file)
            samples = data.get("frame_ms") if isinstance(data, dict) else None
            if not isinstance(samples, list):
                raise ValueError("JSON requires a frame_ms array")
        else:
            data = csv.DictReader(file)
            field = next((name for name in ("MsBetweenPresents", "FrameTime", "frame_ms")
                          if name in (data.fieldnames or [])), None)
            if not field:
                raise ValueError("Expected MsBetweenPresents, FrameTime or frame_ms in milliseconds")
            samples = (row[field] for row in data)
        values = []
        for sample in samples:
            if isinstance(sample, bool) or not isinstance(sample, (int, float, str)):
                raise ValueError("Expected milliseconds")
            ms = float(sample)
            if not 0 < ms <= 60000 or not math.isfinite(1000/ms) or len(values) >= 500000:
                raise ValueError("Invalid or excessive frame time data")
            values.append(ms)
    if len(values) < 100:
        raise ValueError("Provide at least 100 frame times")
    values.sort(reverse=True)
    tail = values[:math.ceil(len(values)/100)]
    return {"label": label, "frames": len(values), "fps": 1000*len(values)/sum(values),
            "low_1": 1000*len(tail)/sum(tail), "longest_ms": values[0]}


def fixture(args, command, stdin=subprocess.DEVNULL):
    proc = subprocess.run([args.exe, *command], stdin=stdin, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=args.timeout, creationflags=HIDDEN)
    if proc.returncode:
        error = proc.stderr.decode("utf-8", "replace")
        # Report fixed failure categories, avoiding machine paths and driver text.
        for key, message in (("Windows cannot decode", "decoder unavailable"),
                             ("No usable hardware video encoder", "encoder unavailable"),
                             ("No encoder", "encoder unavailable"),
                             ("Hardware encoding unavailable", "hardware probe rejected"),
                             ("Decoded frame order", "frame order mismatch"),
                             ("Short decoded", "incomplete decode")):
            if key in error:
                raise RuntimeError(message)
        raise RuntimeError(f"fixture exit {proc.returncode}")
    try:
        return json.loads(proc.stdout)
    except ValueError as err:
        raise RuntimeError("invalid fixture response") from err


def decode(args, path, fps, ten):
    command = [args.ffmpeg, "-nostdin", "-v", "error", "-xerror", "-threads", "2",
               "-i", path, "-map", "0:v:0", "-an", "-vf", "extractplanes=y",
               "-fps_mode", "passthrough", "-pix_fmt", "gray10le" if ten else "gray",
               "-f", "rawvideo", "pipe:1"]
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          creationflags=HIDDEN) as proc:
        try:
            score = ["score", str(fps), str(args.seconds)] + (["--ten-bit"] if ten else [])
            result = fixture(args, score, proc.stdout)
            if proc.wait(timeout=args.timeout):
                raise RuntimeError("FFmpeg decode error")
            return result
        finally:
            if proc.poll() is None:
                proc.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="New folder for MP4 samples and report.json")
    parser.add_argument("--exe", type=Path, default=Path("target/release/examples/bench101.exe"))
    parser.add_argument("--ffmpeg", default=os.environ.get("FFMPEG", "ffmpeg"))
    parser.add_argument("--seconds", type=int, choices=range(1, 11), default=2)
    parser.add_argument("--fps", type=int, nargs="+", choices=(60, 120, 144), default=(60, 120, 144))
    parser.add_argument("--codecs", nargs="+", choices=CODECS, default=CODECS)
    parser.add_argument("--kbps", type=int, default=20000)
    parser.add_argument("--adapter", type=int, help="Zero-based adapter index from bench101 cards")
    parser.add_argument("--timeout", type=int, default=30)
    parser.add_argument("--external", action="append", default=[], metavar="LABEL=FILE")
    args = parser.parse_args()
    if not 128 <= args.kbps <= 200000 or not 1 <= args.timeout <= 300:
        parser.error("Use 128–200000 kbit/s and a 1–300 s timeout")
    try:
        imports = [external(spec) for spec in args.external]
    except (OSError, ValueError, OverflowError, csv.Error, RecursionError):
        parser.error("Invalid external data. Use LABEL=FILE and 100–500000 positive frame times in ms.")
    if not args.exe.is_file():
        parser.error("Build bench101 or specify --exe")
    if not shutil.which(args.ffmpeg):
        parser.error("Set FFMPEG or specify --ffmpeg with the decoder path")
    report = {"fixture": "bench101", "resolution": [1920, 1080], "seconds": args.seconds,
              "kbps": args.kbps, "timeout_s": args.timeout, "runs": [],
              "external": imports}
    cards = fixture(args, ["cards"])
    if not cards or (args.adapter is not None and not 0 <= args.adapter < len(cards)):
        parser.error("No matching hardware adapter")
    args.folder.mkdir()
    for index, gpu in enumerate(cards):
        if args.adapter is not None and index != args.adapter:
            continue
        for codec in dict.fromkeys(args.codecs):
            for fps in dict.fromkeys(args.fps):
                sample = args.folder / f"card{index}-{codec}-{fps}.mp4"
                row = {"index": index, "gpu": gpu["name"], "codec": codec, "fps": fps}
                command = ["run", json.dumps(gpu["card"]), codec, str(fps),
                           str(args.kbps), str(args.seconds), sample]
                phase = "record"
                try:
                    row.update(fixture(args, command))
                    phase = "decode"
                    row.update(decode(args, sample, fps, codec == "hevc-hdr"))
                    row.update(status="ok", sample=sample.name)
                except subprocess.TimeoutExpired:
                    row.update(status="timeout", phase=phase)
                except RuntimeError as err:
                    row.update(status="failed", phase=phase, reason=str(err))
                report["runs"].append(row)
                print(json.dumps(row, ensure_ascii=True), flush=True)
                temporary = args.folder / "report.tmp"
                temporary.write_text(json.dumps(report, indent=2), encoding="utf-8")
                temporary.replace(args.folder / "report.json")
                time.sleep(0.25)
                if row["status"] == "timeout" and phase == "record":
                    break  # Do not keep stressing a stuck driver with this codec.
    if not any(row["status"] == "ok" for row in report["runs"]):
        raise SystemExit("No profile passed recording and independent decode")


if __name__ == "__main__":
    main()
