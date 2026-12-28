# Silune for Windows x64

The MSI installs Silune for the current Windows user. The default executable is `%LOCALAPPDATA%\Programs\Silune\Silune.exe`. The default shortcut is **Start → Silune → Silune**. A clean profile opens the offline editor with a short welcome flow. For an existing profile, exit the tray session and use `Silune.exe --silune` to open the offline editor.

## Install and remove

**A QA MSI replaces the installed Silune MSI.** The filename includes `-QA-`, the installer displays **Silune QA**, and the welcome page warns about replacement. Use the QA MSI only on a disposable Windows machine. For a demo, close Silune and use [the isolated EXE procedure](../../RELEASING.md#independent-qa-without-keys).

1. Download `Silune-7.1.0-windows-x64.msi` from the [v0.7.3 pre-release](https://github.com/kyomi-ml/Silune/releases/tag/v0.7.3). Windows shows the original build number 7.1.0. [Check the SHA-256 and build provenance](../../docs/SILUNE-7.md#verify) before running it.
2. Exit Silune, keep a private copy of `%LOCALAPPDATA%\Pupue` and launch the installer. To switch from a registered ZIP installation, remove it first without profile cleanup. An unregistered ZIP folder containing `.pupue-install.json` is also protected. Choose a separate folder for the MSI.
3. Use **Settings → Apps → Silune** to remove the MSI. The profile, settings, history and backups in `%LOCALAPPDATA%\Pupue` remain available. A Run entry for another executable is preserved.

The default features are `MainFeature` and `StartMenuShortcutFeature`. To add a desktop shortcut and startup shortcut, open PowerShell in a folder containing a single verified MSI and run the following command.

```powershell
$msi = @(Get-ChildItem -File -Filter 'Silune-*-windows-x64.msi' | Where-Object Name -NotLike '*-QA-*')
if ($msi.Count -ne 1) { throw 'Expected exactly one Silune MSI.' }
$features = 'MainFeature,StartMenuShortcutFeature,DesktopShortcutFeature,AutostartFeature'
msiexec.exe /i $msi[0].FullName "ADDLOCAL=$features"
```

## Build from the repository root

Use the Windows x64 Rust MSVC toolchain, Windows SDK, Windows PowerShell 5.1 or later and .NET Framework 4.x. The first run downloads checksum-pinned WiX 3.14.1 into `%TEMP%\pupue-wix314` if needed. No connection is required when these tools and the inputs are already present.

```powershell
# For a local test with an existing Cargo release build
powershell -NoProfile -File scripts\build_msi.ps1 -DistDir .\target\release -QA

# For a release, after preparing the signed payload in dist
powershell -NoProfile -File scripts\build_msi.ps1
```

The builder creates `Silune-<version>-QA-windows-x64.msi` for a test build, or `Silune-<version>-windows-x64.msi` for a release, alongside its `.sha256` file. A build without a signed payload manifest uses QA mode. The version comes from the manifest or Cargo.toml. [The package checks](../../scripts/package_checks.ps1) read the resulting MSI tables and compare the product name, version, UpgradeCode, every file's relative path and size, and the QA warning when applicable.

The fixed UpgradeCode in `Pupue.wxs` identifies this family across versions. It allows a QA upgrade test to exercise the normal replacement path. ZIP registration checks the MSI folder marker and Windows Installer's [RelatedProducts list](https://learn.microsoft.com/en-us/windows/win32/msi/installer-relatedproducts) for earlier releases, including 6.0.0. A separate extraction still works. To switch to a registered ZIP installation, remove the MSI first. The MSI also checks the chosen directory for ZIP ownership before writing files.

The payload includes the GPL and MIT licenses, notices, local guides, illustrations and film. See the [third-party notices](../../THIRD_PARTY_NOTICES.md) for the licensing review status. Authenticode requires a signing certificate. Regenerate the checksum after signing and finalize the signed distribution manifest only after packaging. See [release instructions](../../RELEASING.md).

## Verification

Run `powershell -NoProfile -File scripts\test_install_ownership.ps1` and `powershell -NoProfile -File scripts\test_package_payload.ps1` for isolated tests. The hosted Windows smoke tests install and remove the MSI, check the program and shortcuts, and verify upgrades from 4.0.0, 5.0.0 and 6.0.0. The last route tries ZIP registration before upgrading. After the upgrade it opens the installed editor twice, verifies the original checkpoint, restores to a new folder and compares both presets, notes and draft with the fixture. The rollback test uses a separate copy of the previous data.
