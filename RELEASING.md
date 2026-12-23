# Releasing Pupue

This is the owner checklist for a signed GitHub release.

## One-time setup

1. **Ed25519 release seed** — 64 hex chars, kept offline and added to GitHub Actions secrets as `PUPUE_RELEASE_SIGNING_KEY`. The matching public key is pinned in `src/release.rs`; `scripts/package_release.mjs` refuses a mismatched seed. The release workflow fails in its preflight if the secret is missing or is not 64 hex characters. Back the seed up offline; if it leaks, change the pinned key, rotate the key id and publish a security advisory.
2. **Authenticode certificate** — a publicly trusted code-signing certificate exported as password-protected PFX. Add base64 of the PFX as `WINDOWS_CERT_PFX_BASE64` and its password as `WINDOWS_CERT_PFX_PASSWORD`. Both secrets are optional; set both or neither (preflight fails on a partial pair). Without them, the workflow still builds an unsigned release, Windows shows an unknown publisher and SmartScreen reputation is not established. With them, the signing step must produce a certificate that `Get-AuthenticodeSignature` reports as `Valid`, otherwise the release job fails before publishing.
3. **GitHub repository** — branch protection for `master` requires the `test` and `firmware` check runs (already configured); keep it enabled, enable private vulnerability reporting, and optionally add environments/branch protection for `v*` tags. The working branch is `master`; `.github/workflows/ci.yml` runs on pushes to `master` and `main`, on pull requests and on manual dispatch.
4. **GitHub Pages / screenshots** — optional; update README images and the release notes before public launch.
5. **Remote** — `origin` points to `https://github.com/kyomi-ml/Pupue.git`; the repository is public. Push only after reviewing `git status` and `git ls-files`. Never force-push a published release tag unless intentionally rebuilding unpublished assets.

## Release steps

1. Update `CHANGELOG.md` and the version in `Cargo.toml` / `Cargo.lock` / `scripts/package_release.mjs` (manifest/SBOM/version metadata). `scripts/package_release.mjs` currently hard-codes `version: '4.0.0'` in the manifest and SBOM; the workflow checks both against the tag and fails if they differ.
2. Run locally: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `cargo build --release`, then `powershell -File scripts\build_msi.ps1` (downloads checksum-pinned WiX 3.14.1 to `%TEMP%` on first run) and `powershell -File scripts\package_portable.ps1`.
3. Optional firmware check: `python scripts/stage_firmware_update.py` must leave the pinned manifest hash consistent with `assets/firmware_update/`. Both the CI `firmware` job and the release workflow rebuild the firmware and fail if staging changes any tracked file under `assets/firmware_update/` or `src/firmware_update.rs`.
4. Commit the clean tree, tag the release commit `v4.0.0` (tag must be `v` + the exact `Cargo.toml` package version) and push the tag: `git tag v4.0.0` then `git push origin v4.0.0`. A `v*` tag push runs `.github/workflows/release.yml`. It checks the tag/version pair, stages firmware, tests, builds `target/release/pupue.exe`, optionally Authenticode-signs it, packages and Ed25519-signs the dist metadata, builds `dist/pupue-<version>-windows-x64.msi` (optionally Authenticode-signed) and `dist/pupue-<version>-windows-x64.zip` plus their `.sha256`, runs `--selftest --deep` and `--check-update dist`, verifies artifact hashes and the signed state, attests build provenance for exe/MSI/ZIP, and publishes the GitHub Release with `CHANGELOG.md` as its body.
5. The release assets are deliberately minimal: `pupue.exe` + `.sha256`, `pupue.release.json`, `pupue.sbom.json`, `pupue-<version>-windows-x64.zip` + `.sha256`, `pupue-<version>-windows-x64.msi` + `.sha256`. Documentation lives in the repository, inside the ZIP/MSI, and in the release body (CHANGELOG); do not upload duplicate docs as release assets. The ZIP additionally contains `README.md`, `README.en.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `PERFORMANCE.md`, `SUPPORT.md`, `THIRD_PARTY_NOTICES.md`, the docs and screenshots, and `install.ps1`, `install.cmd`, `uninstall.ps1`, `uninstall.cmd`.
6. To rebuild an existing tag without re-pushing it, dispatch the workflow **on the tag ref**: `gh workflow run release.yml --ref v4.0.0` (the Actions UI must use that tag as the workflow ref). The workflow checks out that ref and applies the same tag/version and secret checks; running it on a branch fails the tag/version preflight.
7. Verify the workflow output: download all assets, compare `pupue.exe`, portable-zip and MSI hashes with their `.sha256` files, run `pupue.exe --check-update <folder-with-release-json>`, and check `Get-AuthenticodeSignature` on exe and MSI (the workflow requires `Valid` when signed; unsigned builds report `NotSigned`). Extract the zip and check `install.cmd`; it carries the exe, metadata, docs, `THIRD_PARTY_NOTICES.md` and the install/uninstall scripts. For the MSI, check a silent per-user install to a temp `INSTALLFOLDER` with `ADDLOCAL=MainFeature`, then uninstall.
8. Add release notes with breaking changes, migration notes and the hardware test matrix.

## Manual local release (no CI)

```powershell
cargo build --release
# optional: .\scripts\sign_pe.ps1 -Path .\target\release\pupue.exe
$env:PUPUE_RELEASE_SIGNING_KEY = (Get-Content "$env:LOCALAPPDATA\Pupue\release-signing-key.hex" -Raw).Trim()
node scripts\package_release.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build_msi.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package_portable.ps1
.\dist\pupue.exe --selftest --deep
.\dist\pupue.exe --check-update dist
```

`scripts\sign_pe.ps1` skips signing (exit 0) when neither certificate variable is set, and fails when only one is set. Inside GitHub Actions it also appends `PUPUE_SIGNED=1` (signed) or `PUPUE_SIGNED=0` (skipped) to `GITHUB_ENV`; the later verification step requires a `Valid` signature when the flag is `1`, requires the unsigned state when it is `0`, and fails if the flag is missing.

Never commit the seed, PFX or its password. The workflow reads secrets only from GitHub Secrets.

## Signing with a self-signed test certificate (local only)

For checking the pipeline without a CA certificate:

```powershell
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=DR1XX Pupue (TEST ONLY)" -CertStoreLocation Cert:\CurrentUser\My
$pfxPwd = ConvertTo-SecureString -String 'test-only' -AsPlainText -Force
Export-PfxCertificate -Cert $cert -FilePath "$env:TEMP\pupue-test.pfx" -Password $pfxPwd | Out-Null
$env:PUPUE_WINDOWS_PFX_BASE64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:TEMP\pupue-test.pfx"))
$env:PUPUE_WINDOWS_PFX_PASSWORD = 'test-only'
.\scripts\sign_pe.ps1 -Path .\target\release\pupue.exe
```

A self-signed signature verifies cryptographically but is **not trusted** on other PCs; do not ship it as a trusted release. The release workflow's `Valid` check is therefore only appropriate for a publicly trusted certificate; it will reject a self-signed PFX secret.

## Publishing checklist

- [ ] `LICENSE`, `THIRD_PARTY_NOTICES.md`, `PRIVACY.md`, `SECURITY.md`, `SUPPORT.md` present and up to date (Rust crate table and license texts match `Cargo.lock`; firmware component/version list matches `packaging/firmware_update.ini` and `assets/firmware_update/`).
- [ ] CI green on Windows: required contexts `test` and `firmware` both pass (branch protection requires them on `master`).
- [ ] Release workflow green; exactly the minimal assets are attached: exe + sha, release manifest, SBOM, ZIP + sha, MSI + sha. No duplicate documentation assets.
- [ ] Exe and MSI SHA-256 verified; Ed25519 manifest verified; portable archive extracts and its `pupue.exe` hash matches `dist/pupue.exe`; MSI silent install/uninstall smoke passed.
- [ ] Authenticode: `Valid` with the expected publisher when certificate secrets are configured; documented as unsigned otherwise.
- [ ] Real hardware flash smoke on a clean Windows VM + current board; notes added to `docs/engineering/STATUS.md`.
- [ ] No secrets in git history or artifacts (`git grep -i -E 'seed|password|private' -- ':!*.md'` reviewed).
