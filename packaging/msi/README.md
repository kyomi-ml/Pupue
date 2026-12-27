# Silune for Windows x64

The MSI installs Silune for the current Windows user. The default executable is `%LOCALAPPDATA%\Programs\Silune\Silune.exe`. The default shortcut is **Start → Silune → Silune**. A clean profile opens the offline editor with a short welcome flow. For an existing profile, exit the tray session and use `Silune.exe --silune` to open the offline editor.

## Install and remove

1. Download the MSI and matching SHA-256 file from the [same release](https://github.com/kyomi-ml/Silune/releases/latest). Verify the [checksum and origin](../../SECURITY.md).
2. Exit Silune, keep a private copy of `%LOCALAPPDATA%\Pupue` and launch the installer. To switch from a registered ZIP installation, remove it first without profile cleanup. An unregistered ZIP folder containing `.pupue-install.json` is also protected. Choose a separate folder for the MSI.
3. Use **Settings → Apps → Silune** to remove the MSI. The profile, settings, history and backups in `%LOCALAPPDATA%\Pupue` remain available. A Run entry for another executable is preserved.

The default features are `MainFeature` and `StartMenuShortcutFeature`. To add a desktop shortcut and startup shortcut, open PowerShell in a folder containing a single verified MSI and run the following command.

```powershell
$msi = @(Get-ChildItem -File -Filter 'Silune-*-windows-x64.msi')
if ($msi.Count -ne 1) { throw 'Expected exactly one Silune MSI.' }
$features = 'MainFeature,StartMenuShortcutFeature,DesktopShortcutFeature,AutostartFeature'
msiexec.exe /i $msi[0].FullName "ADDLOCAL=$features"
```

## Build from the repository root

Use the Windows x64 Rust MSVC toolchain, Windows SDK, Windows PowerShell 5.1 or later and .NET Framework 4.x. The first run downloads checksum-pinned WiX 3.14.1 into `%TEMP%\pupue-wix314` if needed. No connection is required when these tools and the inputs are already present.

```powershell
# For a local test with an existing Cargo release build
powershell -NoProfile -File scripts\build_msi.ps1 -DistDir .\target\release

# For a release, after preparing the signed payload in dist
powershell -NoProfile -File scripts\build_msi.ps1
```

The builder creates `Silune-<version>-windows-x64.msi` and its `.sha256` file in the selected directory. It reads the version from the payload manifest or Cargo.toml. The fixed UpgradeCode in `Pupue.wxs` identifies this MSI family across versions. The installer embeds a small Rust action built from `actions.rs` to check the final folder before writing files. Its own per-user registration is distinct from the ZIP inventory.

The payload includes the GPL and MIT licenses, notices, local guides, illustrations and film. See the [third-party notices](../../THIRD_PARTY_NOTICES.md) for the licensing review status. Authenticode requires a signing certificate. Regenerate the checksum after signing and finalize the signed distribution manifest only after packaging. See [release instructions](../../RELEASING.md).

## Verification

Run `powershell -NoProfile -File scripts\test_install_ownership.ps1` for synthetic ownership and rollback tests. The hosted Windows smoke tests exercise ZIP collision refusal, installed links, shortcuts, version, uninstall and MSI upgrades. Use a disposable runner for those tests. They install and remove the application.
