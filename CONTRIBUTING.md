# Contributing

Thanks for considering a contribution. Please open an issue first for larger changes; security reports go through GitHub private advisories (see `SECURITY.md`).

## Prerequisites

- Windows 10/11 x64.
- Rust 1.85+ (tested on 1.97.1) and MSVC Build Tools.
- Windows SDK with `rc.exe` (`build.rs` compiles `assets/app.rc`).
- For packaging and installer archives: Node.js 20+ (`scripts/package_release.mjs`), Windows PowerShell and .NET Framework 4.x for WiX (`scripts/build_msi.ps1`, `scripts/package_portable.ps1`, `install.ps1`, `uninstall.ps1`). Network is needed only for the first checksum-pinned WiX 3.14.1 download into `%TEMP%`.
- For firmware changes: Python 3.10+ and PlatformIO (also needed by `scripts/stage_firmware_update.py`).
- For flashing changes: a real Pupue/Rival 3-based board; hardware tests cannot run in CI.

## Build and test

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo check --all-targets
cargo build --release
node scripts\package_release.mjs                 # needs the signing seed for a signed dist
powershell -File scripts\build_msi.ps1            # per-user MSI via WiX 3.14.1
powershell -File scripts\package_portable.ps1   # release ZIP with install/uninstall scripts
```

In this repository a local helper sets a project `CARGO_HOME` and VS 2019/2022 Build Tools environment: `scripts\cargo.ps1 test --all-targets` and `scripts\cargo.ps1 build --release`. `scripts\stage_firmware_update.py` rebuilds the embedded firmware bundle and updates `MANIFEST_SHA256`; run it only when firmware sources/assets intentionally change.

The installers are current-user PowerShell scripts: `install.ps1` copies the exe, metadata, docs and uninstallers to `%LOCALAPPDATA%\Programs\Pupue` by default, verifies `pupue.exe.sha256` when present, creates the Start Menu shortcut and the `HKCU\...\Uninstall\Pupue` entry. For an isolated test use `powershell -File scripts\install.ps1 -SourceDir dist -InstallDir "$env:TEMP\pupue-install-test" -NoRegistry -NoStartMenu -NoLaunch` and delete that temporary folder afterwards. `uninstall.ps1` never removes `%LOCALAPPDATA%\Pupue` data unless `-RemoveData` is passed. The MSI is built by `scripts\build_msi.ps1` from `packaging\msi\Pupue.wxs`; its default features and optional switches are documented there. There is no auto-update to maintain.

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
- By contributing you agree your code is licensed under the repository MIT license.
