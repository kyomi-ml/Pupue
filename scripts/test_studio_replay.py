"""Independent decode of continuous and pinned replay outputs. Never plays audio."""
import argparse
import hashlib
import json
from array import array
from pathlib import Path
from test_studio_media import decode, spectrum, test_audio, test_pattern


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.digest()


def inspect(movie, fps, end, markers):
    meta = json.loads(movie.with_suffix(".mp4.silune.json").read_bytes())
    assert meta["schema"] == 1
    assert abs(meta["end_ticks"] - end * 10_000_000) <= 1, meta
    start = meta["start_ticks"] / 10_000_000
    assert 15 - 1e-6 <= end - start <= 17, meta
    assert meta["markers_ms"] == [(int(m * 10_000_000) - 1 - meta["start_ticks"]) // 10000 for m in markers]
    raw = decode(movie, ["-map", "0:v:0", "-vf", "crop=iw:ih/8:0:0,scale=32:1:flags=neighbor",
                         "-fps_mode", "passthrough", "-pix_fmt", "gray", "-f", "rawvideo"])
    first, last = round(start * fps), round(end * fps)
    assert len(raw) == 32 * (last - first), (len(raw) / 32, first, last)
    for i in range(last - first):
        frame = sum((x > 128) << j for j, x in enumerate(raw[32*i:32*i+32]))
        assert frame == i + first, (i, frame, first)
    for track in range(4):
        pcm = array("h", decode(movie, ["-map", f"0:a:{track}", "-af", "aresample=async=1:first_pts=0",
                                        "-f", "s16le", "-ac", "1"]))
        assert abs(len(pcm)-round((end-start)*48000)) <= 1024, (track, len(pcm))
        for second in range(int(start)+1, int(end)):
            pos = round((second-start)*48000)
            onset = next(n for n in range(pos-1920, pos+1920) if abs(pcm[n]) > 700)
            assert abs(onset-pos) <= 1920
            for index, hz in enumerate((400, 600, 800)):
                energy = spectrum(pcm[pos:pos+960], hz)
                assert (energy > 400 if track in (0, index+1) else energy < 100), (track, second, index, energy)
    print(f"PASS {movie.name} frames [{first},{last}), {len(markers)} markers, mix + 3 isolated audio tracks")


def check(folder, fps):
    session = folder / 'session.mp4'
    if session.exists():
        test_pattern(session, 22, fps)
        test_audio(session, 22, 3, fps)
    files = sorted(folder.glob('clip-*.mp4'))
    assert len(files) == 20
    assert len(set(map(digest, files))) == 1
    assert len({digest(f.with_suffix(".mp4.silune.json")) for f in files}) == 1
    assert not list(folder.glob("*.partial"))
    inspect(files[0], fps, 18.5, (9,17))
    inspect(folder / 'tail.mp4', fps, 22, (9,17,20))
    print("PASS 20 byte-identical independent exports, queue drained")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--fps", type=int, default=30)
    options = parser.parse_args()
    check(options.folder, options.fps)
