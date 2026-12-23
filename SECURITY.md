# Security Policy

## Supported versions

| Version | Supported |
|---|---|
| 4.0.0 | yes |
| < 4.0.0 (Python 3.1.11 and earlier) | no |

## Reporting a vulnerability

Please use GitHub's [Security → Report a vulnerability](https://github.com/kyomi-ml/Pupue/security/advisories/new) private advisory for this repository. Do not open a public issue for an exploit or a secret leak. Include:

- affected version and Windows build;
- minimal reproduction (config, command, board/firmware state);
- expected vs actual behaviour;
- whether a real board or only a dry-run was involved.

We aim to acknowledge reports within 5 business days and to ship a fixed release or mitigation note for validated issues. There is no bug bounty.

## Scope

In scope: the Windows host in `src/`, firmware in `firmware/src/`, bundled AVRDUDE/HEX assets in `assets/firmware_update/`, release manifest/signing and update packaging, and the installer/uninstaller/packaging scripts in `scripts/`.

Out of scope: social engineering, physical attacks requiring hardware access beyond the USB/board interface, and promises about whether a specific game/anti-cheat accepts emulated HID devices. Pupue is an external hardware colour trigger; users are responsible for game/ToS compliance.

## Security properties and design

- Config auth key can be DPAPI-protected per Windows user; DPAPI mode survives fallback to `.bak`.
- Release manifest is Ed25519-signed with public key pinned in `src/release.rs`; signature is checked before file hashes. Firmware manifest SHA-256 is pinned in `src/firmware_update.rs`.
- File reads use size limits, regular-file/reparse/hardlink checks, canonical path containment and simple-name validation; profile/log/backup/index files receive a current-user-only DACL.
- Reports and logs redact auth/board/serial/path fields; temporary DPAPI buffers are wiped.
- Firmware pins colour-gate, hold lifecycle and TTL semantics on the board; nonce commits only after a verified PONG; STOP is sent on close, watchdog trip, power/logoff and system shutdown.
- No telemetry and no background network access. `--check-update` only verifies a user-supplied local folder (or the local `updates\` folder) and never installs anything. The explicit tray item «Проверить обновления» / `--check-release` performs a read-only HTTPS GET to the GitHub Releases API through the system `curl.exe` and never downloads or installs anything; «Открыть GitHub Releases» is the only other network-adjacent action and opens the default browser. `install.ps1` verifies `pupue.exe.sha256` when the sidecar is present and copies files into a current-user directory; it writes only current-user shortcuts and the `HKCU\...\Uninstall\Pupue` entry. Any future update feature must verify the signed manifest before replacing files.

## Known limitations

- PE files are **not Authenticode-signed** in the development build. The release workflow supports signing with an owner-supplied certificate; verify the publisher and SHA-256 from `pupue.exe.sha256` and `pupue.release.json`.
- There is no automatic update channel and no network downloader. Updates are manual: download the release MSI (recommended; verify `.msi.sha256`) or the portable ZIP (run `install.cmd`/`install.ps1`, which verifies the exe hash when present). The Ed25519 manifest covers `pupue.exe` and metadata, not the MSI. Authenticode signatures for exe and MSI exist only when an owner certificate is configured.
- The default firmware controller key is public (it is compiled into firmware and defaults); use DPAPI protection and a custom key for stronger remote-control isolation.
- A compromised signing seed can sign a malicious manifest. Keep `%LOCALAPPDATA%\Pupue\release-signing-key.hex` offline/backed up, and rotate the pinned key after any suspected leak.
- Old self-signed Python-era manifests and pre-signature restore points are rejected by design.
- Flashing is a physical operation; an interrupted write can require the Caterina bootloader and a backup `--rollback-firmware`.
