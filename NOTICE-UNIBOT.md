# Unibot attribution — Pupue 5.0.0

This release contains a Rust port of the aim-assist core from **Unibot**:

- Upstream: https://github.com/vike256/Unibot
- Copyright (C) 2026 vike256
- License: GNU General Public License v3.0 or later (GPL-3.0-or-later)
- Upstream files studied/ported: `src/screen.py`, `src/cheats.py`, `src/mouse/base_mouse.py`, `src/configReader.py`

Derived files in this release:
- `src/aim.rs` — HSV mask, dilation, component rectangles, target selection, smoothing/remainder controller, recoil helpers.
- `src/aim_runtime.rs` — Pupue integration; dynamic FOV capture and RawHID aim-move send.
- `firmware/src/main.cpp` — `CMD_AIM_MOVE` relative mouse path via the existing pending/flush/`Mouse.move` pipeline.
- `docs/engineering/AIMBOT.md` — port mapping, configuration and limitations.

Because of this port, **the application as a whole is distributed under GPL-3.0-or-later** (see `LICENSE`). The original Pupue v4.0.0 source from `master` remains available under the MIT License (saved here as `LICENSE-MIT-PUPUE.txt` for reference). Upstream Unibot is distributed without any warranty; see `LICENSE`.

No WinAPI/Interception mouse injection from Unibot was copied or wired in: aim deltas go through Pupue firmware RawHID only.

The MSI payload, the portable ZIP and an installation made by `install.ps1` on this branch include `LICENSE` (GPL-3.0-or-later), `LICENSE-MIT-PUPUE.txt` (the original Pupue MIT text), `LICENSE-UNIBOT-GPL-3.0.txt`, this notice and `THIRD_PARTY_NOTICES.md`. The release workflow checks their presence in the portable archive and the installed MSI payload.
