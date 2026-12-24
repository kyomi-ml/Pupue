# Support

Pupue is a small hardware-adjacent project; please include enough detail to reproduce.

## Before opening an issue

1. Run `pupue.exe --selftest --deep` and `pupue.exe --doctor --json`.
2. If flashing failed, open `%LOCALAPPDATA%\Pupue\flash.log` and copy its last lines.
3. For runtime problems, run `pupue.exe --support-bundle` (or tray menu → «Собрать support bundle») and attach the bundle after reviewing it. It contains sanitized tails of `pupue.log`, `flash.log` and `crash.log`.
4. If the app crashed, attach `%LOCALAPPDATA%\Pupue\crash.log` after reviewing it: it can contain local file paths and stack symbols. It is never uploaded automatically; a sanitized tail is included in the support bundle.
5. Include Windows build, x64/ARM, DPI/monitor setup, Pupue version, board firmware/protocol, and whether a Rival 3/Host Shield board is used.

## Common issues

- **Autostart:** toggle it in the tray menu («Автозапуск: вкл / выкл»); disabling removes both the Run entry and a Startup-folder shortcut. No registry editing is needed.
- **No tray icon:** Windows 11 may hide it under the caret (^). Pin Pupue to the taskbar tray or enable "Other system tray icons". On first launch Pupue shows a one-time balloon explaining that it lives in the tray.
- **Install or update (recommended):** download `pupue-4.0.0-windows-x64.msi` and `pupue-4.0.0-windows-x64.msi.sha256`, verify the hash, and run the MSI. Close Pupue from the tray beforehand; the MSI does not stop it. It is a per-user WiX MSI (no administrator rights), installs to `%LOCALAPPDATA%\Programs\Pupue`, creates `Start Menu\Programs\Pupue\Pupue.lnk` and a Settings → Apps entry. Optional features `DesktopShortcutFeature` / `AutostartFeature` can be selected with `msiexec ... ADDLOCAL=MainFeature,StartMenuShortcutFeature,DesktopShortcutFeature,AutostartFeature`.
- **Install or update (portable ZIP):** download `pupue-4.0.0-windows-x64.zip`, extract it and run `install.cmd` (or `powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1`). If Pupue is running, close it from the tray or pass `-Force`. There is no auto-update.
- **Updating:** use tray → «Проверить обновления» or `pupue.exe --check-release` to ask GitHub whether a newer stable version exists (read-only, no download); then download the newer MSI (recommended) or ZIP and install it over the old version. The MSI installs new program files and leaves `%LOCALAPPDATA%\Pupue` data intact; for the ZIP, run `install.cmd`. `pupue.exe --check-update DIR` only verifies a local signed manifest and reports `current`/`new`; it never downloads or installs.
- **Uninstall and data:** use **Settings → Apps → Pupue** for either installer, or `uninstall.cmd`/`uninstall.ps1` in the portable ZIP install folder. Profile, logs and firmware backups in `%LOCALAPPDATA%\Pupue` are kept; only the ZIP uninstaller has `-RemoveData` (the MSI leaves data for manual deletion).
- **SmartScreen / unknown publisher:** development builds are not signed by a public CA. Verify the exe or MSI `.sha256` and `pupue.release.json` (the manifest covers the exe/metadata, not the MSI). The release workflow Authenticode-signs exe and MSI only when the owner configures a certificate.
- **Menu won't open:** close the old process first (`taskkill /IM pupue.exe /F`) and run the new `pupue.exe`; this was fixed in 4.0.0.
- **Board not answering after flashing or a driver change:** run `pupue.exe --board-status`. It performs a read-only HID handshake, requests SELFTEST and live STATS, then closes; it sends no gate/trigger/timing commands and exits 0 when the handshake succeeds.
- **Flash error:** read `flash.log`; make sure to wait for the second RESET notification. The board must be a supported Leonardo + USB Host Shield 2.0. Backups are in `%LOCALAPPDATA%\Pupue\firmware-backups`.
- **Old restore points fail:** Python-era self-signed manifests are rejected; create a new point with this release.
- **Config location:** `%LOCALAPPDATA%\Pupue\config.json`; override with `--config PATH`. There is no config next to the exe. **Config edits apply after a restart**; live reload is not implemented.

## Security

Do not post keys, full config files, serial numbers, or private paths publicly. See [SECURITY.md](SECURITY.md). For local data details see [PRIVACY.md](PRIVACY.md); reference performance numbers are in [PERFORMANCE.md](PERFORMANCE.md).
