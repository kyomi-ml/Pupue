# Pupue MSI

Per-user Windows Installer package built with WiX Toolset 3.14.1 from `Pupue.wxs` and a harvested payload.

- **Install path:** `%LOCALAPPDATA%\Programs\Pupue` (no elevation required).
- **Default features:** `MainFeature` (exe, metadata, docs, screenshots, firmware-update tools) and `StartMenuShortcutFeature` (`Start Menu\Programs\Pupue\Pupue.lnk`).
- **Optional features:** `DesktopShortcutFeature` (desktop shortcut) and `AutostartFeature` (Startup-folder shortcut). Select with `msiexec /i pupue-<version>-windows-x64.msi ADDLOCAL=MainFeature,DesktopShortcutFeature,AutostartFeature`.
- **Uninstall:** Settings > Apps > Pupue, or `msiexec /x pupue-<version>-windows-x64.msi /qn`. User data in `%LOCALAPPDATA%\Pupue` (profile, firmware backups, logs, signing key) is preserved.
- **Tray-first:** after launch the application shows only a tray icon; Control Center (tray `N`) is an opt-in settings window, not an always-open UI. The MSI wizard belongs to the installer only.
- Close Pupue from the tray before installing or upgrading; the MSI has no process-kill custom action. Running Pupue holds `Global\pupue-trigger`; profile-mutating CLI actions exit 3 until it is closed.
- The MSI is unsigned unless the release workflow has an Authenticode certificate configured. The final Ed25519 schema-2 manifest (`dist/pupue.release.json`) covers the MSI and its `.msi.sha256`; the payload manifest inside the MSI covers exe/sidecar/SBOM.
- The payload includes `LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md` and docs. USB Host Shield 2.0's GPL-2.0 status is flagged `Open legal review` and is not resolved by packaging.

## Build

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build_msi.ps1
# CI/test build (exe in target\release, version from Cargo.toml):
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build_msi.ps1 -DistDir .\target\release
```

`scripts/build_msi.ps1` downloads the official WiX 3.14.1 binaries (`wix314-binaries.zip`, SHA-256 pinned) into `%TEMP%\pupue-wix314` when needed, stages the payload, runs `heat.exe`, `candle.exe` and `light.exe`, and writes `dist\pupue-<version>-windows-x64.msi` plus `.sha256`. It has no other prerequisites beyond Windows PowerShell 5.1+, .NET Framework 4.x (used by WiX), and network access only on the first WiX download.

`Pupue.wxs` carries a fixed UpgradeCode so later versions upgrade earlier ones. `AllowSameVersionUpgrades="yes"` lets a rebuilt 4.1.0 MSI replace the installed 4.1.0 package. The build script reads the version from `dist/pupue.release.json` when present (otherwise Cargo.toml); scripts read the current package version from Cargo.toml.
