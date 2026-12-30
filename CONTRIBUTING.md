# Contributing

Thanks for considering a contribution. Please open an issue first for larger changes; security reports go through GitHub private advisories (see `SECURITY.md`).

The [archived Windows guide](docs/SILUNE-7.md#en) covers build 7.1.0, now listed as pre-release `v0.7.3`. See the [Silune 1.0 roadmap](https://github.com/kyomi-ml/Silune/blob/master/docs/SILUNE-1.0.md) and [packaging notes](https://github.com/kyomi-ml/Silune/blob/master/RELEASING.md) for the next release. Cargo keeps the binary name `pupue.exe`. The packaged app is `Silune.exe`.

## Prerequisites

- Windows 10/11 x64.
- Rust 1.85+ (tested on 1.97.1) and MSVC Build Tools.
- Windows SDK with `rc.exe` (`build.rs` compiles `assets/app.rc`).
- For packaging and installer archives: Node.js 20+ (`scripts/package_release.mjs`), Windows PowerShell and .NET Framework 4.x for WiX (`scripts/build_msi.ps1`, `scripts/package_portable.ps1`, `install.ps1`, `uninstall.ps1`). Network is needed only for the first checksum-pinned WiX 3.14.1 download into `%TEMP%`.
- For firmware changes: Python 3.10+ and PlatformIO (also needed by `scripts/stage_firmware_update.py`).
- For flashing changes: a compatible Leonardo board and USB Host Shield; hardware tests cannot run in CI.

## Build and test

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo check --all-targets
.\scripts\build_camera.ps1
cargo build --release --locked --features desktop-only
node scripts\check_distribution.mjs
node scripts\package_release.mjs                 # dist exe/sidecar/SBOM + payload-stage signed manifest (needs the signing seed)
powershell -File scripts\build_msi.ps1            # per-user MSI via WiX 3.14.1
# optional Authenticode: .\scripts\sign_pe.ps1 -Path .\dist\Silune-<version>-windows-x64.msi
# then always refresh the sidecar: .\scripts\write_sha256.ps1 -Path .\dist\Silune-<version>-windows-x64.msi
powershell -File scripts\package_portable.ps1   # release ZIP with install/uninstall scripts
node scripts\finalize_release.mjs                # final signed manifest covering exe, MSI, ZIP and SBOM
.\dist\Silune.exe --check-update dist
```

In this repository a local helper sets a project `CARGO_HOME` and VS 2019/2022 Build Tools environment: `scripts\cargo.ps1 test --all-targets` and `scripts\cargo.ps1 build --release`. `scripts\stage_firmware_update.py` rebuilds the embedded firmware bundle and updates `MANIFEST_SHA256`; run it only when firmware sources/assets intentionally change.

`scripts\package_release.mjs` and `scripts\finalize_release.mjs` read the version from `Cargo.toml` and both validate the signing seed against the key pinned in `src/release.rs`. `package_release.mjs` signs the payload-stage manifest (exe, exe sidecar, SBOM) that is embedded in the MSI and ZIP; `finalize_release.mjs` must run after the MSI is signed/re-hashed and the ZIP is built, and writes the final `dist/pupue.release.json` covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256. A container cannot contain a signed hash of itself, so only the final dist manifest covers the containers. `scripts\write_sha256.ps1` is the single sidecar writer: re-run it after any Authenticode signing, including the MSI.

The installers are current-user PowerShell scripts: `install.ps1` copies the exe, metadata, GPL/MIT notices, docs and uninstallers to `%LOCALAPPDATA%\Programs\Silune` by default and creates the Start Menu shortcut and the `HKCU\...\Uninstall\Silune` entry. It requires `Silune.exe.sha256` and `pupue.release.json`, checks the exe hash against both, checks the sidecar hash against the manifest, and then runs the staged executable's `--check-update` for the pinned-key Ed25519 check as an additional step after the hashes. PowerShell does not reimplement Ed25519; Authenticode is the publisher-identity anchor when the exe is signed, and an unsigned development build only gets a warning. A present but invalid Authenticode signature is refused. For an isolated test use `powershell -File scripts\install.ps1 -SourceDir dist -InstallDir "$env:TEMP\silune-install-test" -NoRegistry -NoStartMenu -NoLaunch` and delete that temporary folder afterwards. `uninstall.ps1` never removes `%LOCALAPPDATA%\Pupue` data unless `-RemoveData` is passed. The MSI is built by `scripts\build_msi.ps1` from `packaging\msi\Pupue.wxs`; its default features and optional switches are documented there. There is no auto-update to maintain.

## First contributions without a controller

- **Localization.** Open Profiles at 125% with a long language, switch to a small window, import a test file and check that the error and action are visible. Include the language and size and add a focused case to the offline browser tests.
- **Accessibility.** In an isolated editor, open the command palette with Ctrl+K, start a backup, inspect the copy, close the dialog with Escape and check focus returns to the previous action. Record the exact keyboard sequence.
- **Compatibility.** Use the [device report form](https://github.com/kyomi-ml/Silune/issues/new?template=device.yml). State the application version, Windows version, scaling, connection and whether a physical device or a simulated bridge was used. Remove serial numbers, identities, paths and private settings.

The default build includes the desktop editor and Lab. It excludes the firmware image and writer. Run the following in a fresh PowerShell session in the repository root with Rust MSVC and the Windows SDK installed.

```powershell
$env:PUPUE_DATA_DIR = Join-Path $env:TEMP ("silune-editor-" + [guid]::NewGuid().ToString("N"))
$env:PUPUE_APP_DIR = $env:PUPUE_DATA_DIR
.\scripts\test_native_desktop.ps1 -Preview
cargo test --locked --all-targets
cargo run --locked --bin pupue -- --silune
```

The [native desktop guide](https://github.com/kyomi-ml/Silune/blob/master/desktop/README.md) explains the offline harness. Keep Windows autostart and user profiles unchanged during testing.

## Coding rules

- Keep the public CLI/backward compatibility of profile fields and protocol v5; do not change protocol constants or offsets without a protocol version bump and firmware+client+golden-vector tests.
- Never introduce network calls without explicit design, test coverage, and a privacy note.
- Use `safeio` for untrusted files; do not add unbounded `fs::read` of external manifests/backups.
- Add a regression test for every bug fix; hardware-dependent changes need a documented manual test in the PR.
- Keep Russian UI strings consistent; English documentation is welcome; new user-facing text should be easy to translate.
- Do not commit: `release-signing-key.hex`, personal config/history, `target/`, `.cargo-home/`, `firmware/.pio/`, `dist/` (generated), or user data. `assets/` binaries are tracked intentionally.

## Pull requests

- Explain user-visible behaviour and risks in the PR description.
- Include tests or a manual verification section with commands and outputs.
- If firmware is touched: attach `flash.log`-style evidence from a real board, or explicitly state "not flashed".
- Do not update `assets/firmware_update` or the pinned manifest hash by hand: use `python scripts/stage_firmware_update.py`.
- By contributing you agree your code is licensed under the repository's GPL-3.0-or-later license (see `LICENSE`; the original Pupue MIT text is kept in `LICENSE-MIT-PUPUE.txt`).
