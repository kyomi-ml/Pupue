# Support

Pupue is a small hardware-adjacent project; please include enough detail to reproduce.

## Before opening an issue

1. Run `pupue.exe --selftest --deep` and `pupue.exe --doctor --json`.
2. If flashing failed, open `%LOCALAPPDATA%\Pupue\flash.log` and copy its last lines.
3. For runtime problems, run `pupue.exe --support-bundle` (or tray menu → «Собрать support bundle») and attach the bundle after reviewing it. It contains sanitized tails of `pupue.log`, `flash.log` and `crash.log`.
4. If the app crashed, attach `%LOCALAPPDATA%\Pupue\crash.log` after reviewing it: it can contain local file paths and stack symbols. It is never uploaded automatically; a sanitized tail is included in the support bundle.
5. Include Windows build, x64/ARM, DPI/monitor setup, Pupue version, board firmware/protocol, and whether a Rival 3/Host Shield board is used.

## Common issues

- **No tray icon:** Windows 11 may hide it under the caret (^). Pin Pupue to the taskbar tray or enable "Other system tray icons". On first launch Pupue shows a one-time balloon explaining that it lives in the tray.
- **Install or update:** download `pupue-4.0.0-windows-x64.zip`, extract it and run `install.cmd` (or `powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1`). There is no MSI installer and no auto-update. If Pupue is running, close it from the tray or pass `-Force`. The default install is per-user in `%LOCALAPPDATA%\Programs\Pupue` with a Start Menu shortcut and a Settings → Apps entry; no administrator rights are required.
- **Updating:** download the newer ZIP and run its `install.cmd`; the installer replaces the program files and leaves `%LOCALAPPDATA%\Pupue` data intact. `pupue.exe --check-update DIR` only verifies a local signed manifest and reports `current`/`new`; it never downloads or installs.
- **Uninstall and data:** use **Settings → Apps → Pupue** or `uninstall.cmd`/`uninstall.ps1` in the install folder. Profile, logs and firmware backups in `%LOCALAPPDATA%\Pupue` are kept unless you pass `-RemoveData`.
- **SmartScreen / unknown publisher:** development builds are not signed by a public CA. Verify `pupue.exe.sha256` and `pupue.release.json`; the release workflow can Authenticode-sign when the owner configures a certificate.
- **Menu won't open:** close the old process first (`taskkill /IM pupue.exe /F`) and run the new `pupue.exe`; this was fixed in 4.0.0.
- **Board not answering after flashing or a driver change:** run `pupue.exe --board-status`. It performs a read-only HID handshake, requests SELFTEST and live STATS, then closes; it sends no gate/trigger/timing commands and exits 0 when the handshake succeeds.
- **Flash error:** read `flash.log`; make sure to wait for the second RESET notification. The board must be a supported Leonardo + USB Host Shield 2.0. Backups are in `%LOCALAPPDATA%\Pupue\firmware-backups`.
- **Old restore points fail:** Python-era self-signed manifests are rejected; create a new point with this release.
- **Config location:** `%LOCALAPPDATA%\Pupue\config.json`; override with `--config PATH`. There is no config next to the exe. **Config edits apply after a restart**; live reload is not implemented.

## Security

Do not post keys, full config files, serial numbers, or private paths publicly. See [SECURITY.md](SECURITY.md). For local data details see [PRIVACY.md](PRIVACY.md); reference performance numbers are in [PERFORMANCE.md](PERFORMANCE.md).
