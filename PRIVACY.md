# Privacy

Pupue is local-first. It has **no telemetry, analytics, accounts, cloud service or background network traffic**.

## What is stored locally

| Location | Purpose |
|---|---|
| `%LOCALAPPDATA%\Pupue\config.json` | Effective profile. Contains settings; `auth_key` is protected with Windows DPAPI when the profile is protected. |
| `%LOCALAPPDATA%\Pupue\config.json.bak`, `.last-good` | Recovery copies; same protections/ACL as config. |
| `%LOCALAPPDATA%\Pupue\.config.json.history\` | Optional profile history. |
| `%LOCALAPPDATA%\Pupue\onboarding-v1` | Local marker written when the one-time first-launch balloon has been shown. It contains no personal data and is not sent anywhere. |
| `%LOCALAPPDATA%\Pupue\firmware_update\` | Embedded firmware bundle unpacked for verification/flashing. |
| `%LOCALAPPDATA%\Pupue\firmware-backups\` | Application/EEPROM readbacks saved before flashing (contain old firmware). |
| `%LOCALAPPDATA%\Pupue\reports\` | User-requested diagnostics reports (TXT+JSON). Paths/tokens are redacted. |
| `%LOCALAPPDATA%\Pupue\flash.log`, `pupue.log` | Local diagnostic logs; paths are redacted. |
| `%LOCALAPPDATA%\Pupue\crash.log` | Local panic record: timestamp, panic description and backtrace. It can contain file paths or stack symbols; it is never uploaded; a sanitized tail is included in a support bundle. Review it before sharing. |
| `%LOCALAPPDATA%\Pupue\restore-points\` | Optional local restore-point sets. |
| `%LOCALAPPDATA%\Pupue\support\pupue-support-*\` | User-created support bundle; sanitized copies only. |
| `%LOCALAPPDATA%\Programs\Pupue\` | Default program folder when installed with the MSI or `install.cmd`/`install.ps1`. Contains the exe, metadata, root docs and uninstall scripts. |
| Start Menu / optional Desktop and Startup shortcuts, Windows Installer registration, `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pupue`, and optionally `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Pupue` when the tray Autostart toggle is enabled | Current-user shortcuts and the Settings → Apps entry written by the MSI, and by `install.ps1` (unless `-NoStartMenu`/`-NoRegistry` is used). |
| `%LOCALAPPDATA%\Pupue\release-signing-key.hex` | Developer signing seed only, if the release builder stored one locally. **Users should never have this file; it is not part of a release.** |

`--support-bundle` (also available from the tray menu) creates a folder containing doctor output, redacted config, latest session, recent reports, a `pupue.log` tail and sanitized tails of `flash.log` and `crash.log`. Review it before sharing; reports are aggregate diagnostics. No auth_key, board serial, or absolute user path is intentionally included.

## Controlling data

Use **Settings → Apps → Pupue** for the MSI (or ZIP install), or `uninstall.cmd`/`uninstall.ps1` in the portable ZIP install folder, to remove program files, shortcuts and the uninstall entry; add `-RemoveData` to the ZIP uninstaller to also delete `%LOCALAPPDATA%\Pupue` (the MSI leaves data for manual deletion). Deleting that data folder by hand removes all local profile, report, log and marker data. Use `--config PATH` to keep a specific profile elsewhere. Reports/logs are never uploaded automatically.

## Network

The release exe makes no background network requests. `--check-update [DIR]` checks only local files (the given folder, or `updates\` next to the exe) and never downloads or installs anything. The explicit tray item «Проверить обновления» and `--check-release` send one HTTPS GET to `https://api.github.com/repos/kyomi-ml/Pupue/releases/latest` through Windows `curl.exe`; no identifiers are sent except the HTTP User-Agent `Pupue/<version>`, and the response is not stored. They do not download or install anything. «Открыть GitHub Releases» opens the GitHub release page in the default browser. The installer scripts and MSI make no network requests; installation happens from a local file.
