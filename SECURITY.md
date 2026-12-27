# Security Policy

## Supported versions

| Version | Supported |
|---|---|
| 7.0.0 | yes |
| 6.0.0 | yes |
| 5.0.0 | yes |
| 4.x and older | no |

## Verify Silune 7.0.0

The [Windows x64 MSI](https://github.com/kyomi-ml/Silune/releases/download/v7.0.0/Silune-7.0.0-windows-x64.msi) is the only installer published for 7.0.0. Before opening it, [compare its SHA-256 and verify the GitHub build attestation](docs/SILUNE-7.md#verify) in PowerShell. Stop on any failure. The MSI and the executable have no Authenticode publisher signature. Windows may show an unknown publisher warning.

The [signed build manifest](https://github.com/kyomi-ml/Silune/blob/master/docs/releases/v7.0.0/pupue.release.json) records the MSI digest alongside other build outputs kept for verification. The desktop edition excludes board programming, image recovery and registration. References below to the embedded bundle apply to earlier versions.

## Verify Silune 6.0.0

Download a package and its matching `.sha256` file from the [6.0.0 release](https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0). Open PowerShell in your download folder. For the ZIP or the standalone executable, replace the filename on the first line with `Silune-6.0.0-windows-x64.zip` or `Silune.exe`.

```powershell
$file = 'Silune-6.0.0-windows-x64.msi'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw -ErrorAction Stop).Trim() -split '\s+')[0]
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($actual -ne $expected) { throw 'Checksum mismatch' }
gh attestation verify $file --repo kyomi-ml/Silune --signer-workflow kyomi-ml/Silune/.github/workflows/release.yml
if ($LASTEXITCODE -ne 0) { throw 'Build provenance check failed' }
```

The checksum detects changes to a file. The GitHub CLI command checks the artifact against the recorded release workflow. The 6.0.0 Windows files do not have an Authenticode publisher signature. Windows may show an unknown publisher warning. If a check fails, stop and get a fresh copy from the release page.

## Verify the 5.0.0 Windows executable

Download `pupue.exe` from the [5.0.0 release](https://github.com/kyomi-ml/Silune/releases/tag/v5.0.0) and run this command in the download directory with GitHub CLI.

```powershell
gh attestation verify .\pupue.exe --owner kyomi-ml --signer-workflow kyomi-ml/Pupue/.github/workflows/release.yml --source-digest 62851746815e8c15e58ad79496b2c399a93e0837
```

The [5.0.0 release workflow](https://github.com/kyomi-ml/Silune/actions/runs/51987543419) ran before the repository was renamed. Its certificate records `kyomi-ml/Pupue` and the revision that dispatched the build. Keep both values as written for this version. If verification fails, stop before running the file.

## Reporting a vulnerability

Please use GitHub's [Security → Report a vulnerability](https://github.com/kyomi-ml/Silune/security/advisories/new) private advisory for this repository. Do not open a public issue for an exploit or a secret leak. Include:

- affected version and Windows build;
- minimal reproduction (config, command, board/firmware state);
- expected vs actual behaviour;
- whether a real board or only a dry-run was involved.

We aim to acknowledge reports within 5 business days and to ship a fixed release or mitigation note for validated issues. There is no bug bounty.

## Scope

In scope: the Windows host in `src/`, firmware in `firmware/src/`, bundled AVRDUDE/HEX assets in `assets/firmware_update/`, release manifest/signing and update packaging, and the installer/uninstaller/packaging scripts in `scripts/`.

Out of scope: social engineering, physical attacks requiring hardware access beyond the USB/board interface, and promises about whether a specific game/anti-cheat accepts emulated HID devices. Silune is an external hardware colour trigger/aim assist; users are responsible for game/ToS compliance.

## Security properties and design

- Config auth key can be DPAPI-protected per Windows user; DPAPI mode survives fallback to `.bak`.
- **Profile seal v5** is HMAC-SHA256 over all 86 `config::DEFAULTS` keys (including all `aim_*`, `capture_fps` and safety keys), keyed by the raw `auth_key` string; old v2/v3/v4 seals and the legacy digest still verify. A v4 profile upgrades to v5 on save.
- `Config.seal_ok` records whether the loaded seal verified. `Config::save()` refuses to overwrite an invalid seal and never silently re-seals tampered settings; `--seal-config` is the explicit repair. `--enable-aim`/`--disable-aim` also refuse an invalid seal. `--protect-profile` pre-validates and keeps DPAPI mode.
- Mutating profile CLI commands (`--enable-aim`, `--disable-aim`, `--seal-config`, `--protect-profile`, `--restore-profile`, `--control-center`) check the named mutex `Global\pupue-trigger` and return exit 3 while a tray instance is running. The running instance is the only profile writer; valid `config.json` edits are live-reloaded with seal/source checks.
- `src/release.rs` checks the Ed25519 signature with the pinned public key before checking file hashes. The final schema-2 manifest records the executable, MSI, ZIP, their checksums and the SBOM. Only the MSI is attached to the 7.0.0 release. The embedded manifest covers the executable, its checksum and the SBOM because a package cannot include its own final hash. The verifier checks any listed packages and checksum files present in the folder. Firmware manifest SHA-256 is pinned in `src/firmware_update.rs`.
- File reads use size limits, regular-file/reparse/hardlink checks, canonical path containment and simple-name validation; profile/log/backup/index files receive a current-user-only DACL.
- Reports and logs redact auth/board/serial/path fields; temporary DPAPI buffers are wiped. A panic writes a local `crash.log`; a sanitized tail goes into support bundles. Relative log names always go to `%LOCALAPPDATA%\Pupue`.
- Firmware pins colour-gate, hold lifecycle and TTL semantics on the board; nonce commits only after a verified PONG; STOP is sent on close, watchdog trip, power/logoff and system shutdown. Pause fails closed if STOP is not confirmed (HID link closed, unarmed reconnect). Aim/recoil require firmware 8 and `CAP_AIM_MOVE`; `CMD_AIM_MOVE` is authenticated and expressly clamped (host ±512, firmware ±512), and commands are rate-limited (400/s).
- No telemetry and no background network access. `--check-update` verifies a local application folder (or `updates\`) and never installs anything. It needs the executable, its checksum, the signed manifest and the schema-2 SBOM. For a downloaded MSI, use the [installer checks](docs/SILUNE-7.md#verify). The explicit tray **Check for updates** action or `--check-release` performs one read-only HTTPS GET to the GitHub Releases API through `curl.exe`. «Open GitHub Releases» opens the browser. For script-based installations, `install.ps1` requires sidecars and `pupue.release.json`, checks executable and sidecar hashes against both, validates signature shape and runs `--check-update` for Ed25519 verification. A present Authenticode signature must be `Valid`. The script warns on unsigned builds and writes only current-user files, shortcuts and `HKCU\...\Uninstall\Silune`. Any future update feature must verify the signed manifest before replacing files.

## Known limitations

- The 7.0.0 MSI and executable are **unsigned under Authenticode**. The release workflow supports an owner-supplied certificate. If configured, it must produce `Valid` or the release fails. Authenticode establishes the Windows publisher identity. Ed25519 and SHA-256 verify integrity relative to the pinned key.
- Updates are manual. [Verify the MSI](docs/SILUNE-7.md#verify) before running it. The final schema-2 manifest binds filenames to the signed version. The verifier rejects unlisted SBOM, MSI and ZIP files and unknown entries. The SBOM is minimal and has no licence or purl graph. Its hash is covered by the manifest, but the verifier does not individually re-read `build_inputs`.
- The default firmware controller key is public (compiled into firmware/defaults); use DPAPI protection and a custom key for stronger isolation.
- A compromised signing seed can sign a malicious manifest. Keep `%LOCALAPPDATA%\Pupue\release-signing-key.hex` offline; rotate the pinned key after suspected leak.
- Old self-signed Python-era manifests and pre-signature restore points are rejected by design.
- Flashing is a physical operation; an interrupted write can require the Caterina bootloader and a backup `--rollback-firmware`.
- **Licensing caveat (not resolved):** this aim branch is GPL-3.0-or-later due to the Unibot port; the bundled USB Host Shield 2.0 firmware dependency carries GPL-2.0-only headers. Its GPLv3 compatibility requires legal review before redistribution and is flagged `Open legal review` in `THIRD_PARTY_NOTICES.md`. This is a licence-compliance risk, not a security fix.
