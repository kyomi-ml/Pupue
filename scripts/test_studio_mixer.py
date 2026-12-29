"""Check routing, gain, live mute, PTT and delay in the exported H.264/AAC file."""
import sys
from array import array
from pathlib import Path
from test_studio_media import decode, spectrum, test_pattern


def verify(movie):
    test_pattern(movie, 6, 30)
    for track in range(6):
        raw = array("h", decode(movie, ["-map", f"0:a:{track}", "-f", "s16le", "-ac", "2"]))
        assert abs(len(raw) - 6*48000*2) <= 2048
        for side in range(2):
            audio = raw[side::2]
            for ms in (230, 930, 1130, 1360, 1840, 2110, 2890, 3120, 4320, 5850):
                start = ms*48
                block = audio[start:start+1920]
                expected = {}
                if track in (0, 2):
                    expected[400+100*side] = 2048
                if track == 1:
                    expected[600] = 2048
                if track in (0, 3) and 1250 < ms < 3000:
                    expected[800] = 1024
                if track in (0, 4, 5) and ms < 2000:
                    expected[1000] = 1024
                for hz in (400, 500, 600, 800, 1000):
                    energy = spectrum(block, hz)
                    level = expected.get(hz, 0)
                    assert abs(energy - level) < max(75, level*0.22), (track, side, ms, hz, energy, level)
            if track == 3:
                onset = next(i for i, a in enumerate(audio) if abs(a)>700)/48
                end = max(i for i, a in enumerate(audio) if abs(a)>700)/48
                assert 1240 < onset < 1310 and 2990 < end < 3060, (onset, end)
                assert max(abs(a) for a in audio[int(3.1*48000):]) < 40
        print(f"PASS AAC {track+1} stereo, isolation, live levels and timing")


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
