"""Check the vendor of the explicitly selected card and decode each real output."""
import argparse
import json
from pathlib import Path
from test_studio_media import test_audio, test_pattern

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--require", action="append", choices=["AMD", "NVIDIA", "Intel"])
    args = parser.parse_args()
    passed = set()
    for i, card in enumerate(json.loads((args.folder / "report.json").read_bytes())):
        if not card["file"]:
            print("NO OUTPUT", card["name"])
            continue
        assert card["file"] == f"card-{i}.mp4"
        path = args.folder / card["file"]
        test_pattern(path, 3, card["video"]["fps"])
        test_audio(path, 3, 3, card["video"]["fps"])
        print("PASS", card["brand"], card["name"])
        passed.add(card["brand"])
    assert passed, "A hardware-encoded file is required"
    for vendor in args.require or []:
        assert vendor in passed, f"No proven hardware output on {vendor}"
