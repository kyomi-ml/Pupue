# Unibot attribution — project history

Earlier releases included a Rust port of the aim-assist core from **Unibot**. The trigger-only desktop app removes the port. This attribution is retained for the historical source and the unchanged firmware source in the repository.

- Upstream: https://github.com/vike256/Unibot
- Copyright (C) 2026 vike256
- License: GNU General Public License v3.0 or later (GPL-3.0-or-later)
- Upstream files studied/ported: `src/screen.py`, `src/cheats.py`, `src/mouse/base_mouse.py`, `src/configReader.py`

The [historical port notes](https://github.com/kyomi-ml/Silune/blob/v7.0.2/docs/engineering/AIMBOT.md) identify the derived files in release 7.0.2. The desktop distribution omits the firmware image.

Because of this port, **the application as a whole is distributed under GPL-3.0-or-later** (see `LICENSE`). The original Pupue v4.0.0 source from `master` remains available under the MIT License (saved here as `LICENSE-MIT-PUPUE.txt` for reference). Upstream Unibot is distributed without any warranty; see `LICENSE`.

The MSI payload, the portable ZIP and an installation made by `install.ps1` on this branch include `LICENSE` (GPL-3.0-or-later), `LICENSE-MIT-PUPUE.txt` (the original Pupue MIT text), `LICENSE-UNIBOT-GPL-3.0.txt`, this notice and `THIRD_PARTY_NOTICES.md`. The release workflow checks their presence in the portable archive and the installed MSI payload.
