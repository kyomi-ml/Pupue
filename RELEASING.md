# Releasing Silune

This checklist covers release packaging and the signed Silune manifest. Examples use `v6.0.0`. Use the version being published when cutting a new release. Keep a published tag and its assets intact. Local QA packages stay separate from the public release.

Cargo builds `target/release/pupue.exe`. Packaging copies that binary to `dist/Silune.exe` before hashing. The metadata files `pupue.release.json` and `pupue.sbom.json` keep their established names. The [5.0.0 instructions](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASING.md) apply to the older package layout.

## One-time setup

1. **Ed25519 release seed** — 64 hex chars, kept offline and added to GitHub Actions secrets as `PUPUE_RELEASE_SIGNING_KEY`. The matching public key is pinned in `src/release.rs`; `scripts/package_release.mjs` and `scripts/finalize_release.mjs` both refuse a mismatched seed. The release workflow fails in its preflight if the secret is missing or is not 64 hex characters. Back the seed up offline; if it leaks, change the pinned key, rotate the key id and publish a security advisory.
2. **Authenticode certificate** — a publicly trusted code-signing certificate exported as password-protected PFX. Add base64 of the PFX as `WINDOWS_CERT_PFX_BASE64` and its password as `WINDOWS_CERT_PFX_PASSWORD`. Both secrets are optional; set both or neither (preflight fails on a partial pair). Without them, the workflow still builds an unsigned release, Windows shows an unknown publisher and SmartScreen reputation is not established. With them, the signing step must produce a certificate that `Get-AuthenticodeSignature` reports as `Valid`, otherwise the release job fails before publishing. Authenticode is the publisher-identity anchor; the hash/Ed25519 checks are not a substitute for it.
3. **GitHub repository** — branch protection for `master` requires the `test` and `firmware` check runs (already configured); keep it enabled, enable private vulnerability reporting, and optionally add environments/branch protection for `v*` tags. The working branch is `master`; `.github/workflows/ci.yml` runs on pushes to every branch (including feature branches), on pull requests and on manual dispatch.
4. **GitHub Pages / screenshots** — optional; update README images and the release notes before public launch.
5. **Remote** — `origin` points to `https://github.com/kyomi-ml/Silune.git`; the repository is public. Push only after reviewing `git status` and `git ls-files`. Preserve all published release tags.

## Release steps

1. Update `CHANGELOG.md`, `RELEASE_NOTES.md`, the Windows resources in `assets/app.rc` and the version in `Cargo.toml` / `Cargo.lock`. `scripts/package_release.mjs` and `scripts/finalize_release.mjs` read the version from the `[package]` section of `Cargo.toml` and derive the manifest, SBOM and MSI/ZIP filenames from it. The public check derives its target from the selected tag and the package version. The workflow checks the manifest and SBOM versions against the tag and fails if they differ.
2. Run locally: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `cargo build --release`, export the signing seed, then `node scripts\package_release.mjs`, `powershell -File scripts\build_msi.ps1` (downloads checksum-pinned WiX 3.14.1 to `%TEMP%` on first run), optional MSI Authenticode signing followed by `scripts\write_sha256.ps1`, `powershell -File scripts\package_portable.ps1` and `node scripts\finalize_release.mjs`. Verify with `--selftest --deep` and `--check-update dist` (the commands are listed under “Manual local release”).
3. Optional firmware check: `python scripts/stage_firmware_update.py` must leave the pinned manifest hash consistent with `assets/firmware_update/`. Both the CI `firmware` job and the release workflow rebuild the firmware and fail if staging changes any tracked file under `assets/firmware_update/` or `src/firmware_update.rs`.
4. Commit the clean tree, tag the release commit `vX.Y.Z` (tag must be `v` + the exact `Cargo.toml` package version) and push the tag: `git tag vX.Y.Z` then `git push origin vX.Y.Z`. A `v*` tag push runs `.github/workflows/release.yml`. It checks the tag/version pair and secrets, runs `cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings`, stages firmware, tests, builds `target/release/pupue.exe`, optionally Authenticode-signs the exe, runs `package_release.mjs` (payload manifest), builds `dist/Silune-<version>-windows-x64.msi`, optionally Authenticode-signs it, **recomputes `.msi.sha256` with `scripts/write_sha256.ps1` after signing**, builds the ZIP plus `.sha256`, runs `finalize_release.mjs` (final Ed25519 manifest covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP, ZIP.sha256), runs `--selftest --deep` and `--check-update dist`, verifies hashes/signature state/ZIP+MSI GPL payload, smoke-tests the MSI and the portable `install.ps1`, attests build provenance for the artifacts, manifest, SBOM and sidecars, and publishes the GitHub Release with `RELEASE_NOTES.md` as its body.
5. The release includes `silune-6.mp4` for the preview and these package files — `Silune.exe` + `.sha256`, `pupue.release.json`, `pupue.sbom.json`, `Silune-<version>-windows-x64.zip` + `.sha256`, `Silune-<version>-windows-x64.msi` + `.sha256`. Documentation lives in the repository, inside the ZIP/MSI, and in the release notes; do not upload duplicate docs as release assets. The ZIP additionally contains `README.md`, `README.en.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `PERFORMANCE.md`, `SUPPORT.md`, `THIRD_PARTY_NOTICES.md`, `LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, the docs and screenshots, and `install.ps1`, `install.cmd`, `uninstall.ps1`, `uninstall.cmd`.
6. To retry an unpublished release with the original workflow, dispatch on the tag using `gh workflow run release.yml --ref vX.Y.Z`. If the workflow itself needs a fix, merge it into `master` and run `gh workflow run release.yml --ref master -f release_tag=vX.Y.Z`. This preserves the tag. The job checks ancestry and restricts differences to the release workflow, this guide, both READMEs, release notes, logo and two preview files. It builds the executable from the tagged tree and takes the reviewed presentation from the dispatch commit before packaging. The attestation identifies that workflow commit. Verify the archive's video against the standalone MP4 and inspect the release page before announcing it.
7. Verify the workflow output: download all assets, compare `Silune.exe`, portable-zip and MSI hashes with their `.sha256` files, run `Silune.exe --check-update <folder-with-release-json>` (on `dist` it verifies every listed file that is present, including MSI/ZIP/SBOM), and check `Get-AuthenticodeSignature` on exe and MSI (the workflow requires `Valid` when signed; unsigned builds report `NotSigned`). Extract the zip and check `install.cmd`; it carries the exe, sidecar, manifest, SBOM, GPL/MIT notices, docs and install/uninstall scripts, and `install.ps1` refuses to run without `Silune.exe.sha256` and `pupue.release.json`. For the MSI, check a silent per-user install to a temp `INSTALLFOLDER` with `ADDLOCAL=MainFeature`, then uninstall; the installed folder must contain the GPL/MIT notice files.
8. Confirm the public release page lists the correct version, migration instructions, hardware test scope, download links and film. Run the [published download check](#published-download-check) from the tag and review the result on a clean Windows runner.

## Published download check

Use the reviewed digests of the standalone EXE and ZIP from step 7. In PowerShell, run the following from the repository root. Supply each SHA-256 digest as 64 hex digits without a filename or prefix.

```powershell
$tag = Read-Host 'Published tag, e.g. v6.0.1'
$exeHash = Read-Host 'Reviewed SHA-256 for Silune.exe'
$zipHash = Read-Host 'Reviewed SHA-256 for the corresponding Windows x64 ZIP'
gh workflow run verify-published.yml --ref $tag -f "exe_sha256=$exeHash" -f "zip_sha256=$zipHash"
gh run list --workflow verify-published.yml --branch $tag --limit 3
```

[Verify published Silune](https://github.com/kyomi-ml/Silune/actions/workflows/verify-published.yml) runs manually on the selected release tag. The workflow compares its package version to the tag, verifies both public downloads against the supplied digests and checks their GitHub attestations against the release workflow, source commit and tag. It compares both copies of the EXE, checks the Windows file version and runs the UI test from the tagged commit. A manual rebuild from another revision has different provenance. Investigate any mismatch before announcing the release. The original v6.0.0 tag retains its original workflow.

For the [5.0.0 archive](docs/engineering/QA-5.0.0.md), explicitly run `gh workflow run verify-published.yml --ref master -f archive_5=true` without hashes. This selects the pinned 5.0.0 hashes and historical UI test. A branch push runs only the local workflow regression tests. Run `pwsh -NoProfile -File scripts/test_published_workflow.ps1` to exercise the selection rules offline.

## Manifest stages

`scripts/package_release.mjs` signs a payload-stage schema 2 manifest covering `Silune.exe`, `Silune.exe.sha256` and `pupue.sbom.json`; that manifest is embedded in the MSI and ZIP so `install.ps1` can verify the payload. A container cannot contain a signed hash of itself. After the MSI is signed/re-hashed and the ZIP is built, `scripts/finalize_release.mjs` replaces `dist/pupue.release.json` with the final schema 2 manifest covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256. Only that final manifest is the published release asset and is used by `--check-update dist`; do not rebuild the MSI/ZIP after finalization. `install.ps1` in an extracted ZIP or MSI installation uses the embedded payload-stage manifest, which legitimately does not list the container itself.

## Manual local release (no CI)

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
# optional exe Authenticode: .\scripts\sign_pe.ps1 -Path .\target\release\pupue.exe
$env:PUPUE_RELEASE_SIGNING_KEY = (Get-Content "$env:LOCALAPPDATA\Pupue\release-signing-key.hex" -Raw).Trim()
node scripts\package_release.mjs
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build_msi.ps1
# optional MSI Authenticode: .\scripts\sign_pe.ps1 -Path .\dist\Silune-<version>-windows-x64.msi
.\scripts\write_sha256.ps1 -Path .\dist\Silune-<version>-windows-x64.msi   # always refresh after build/sign
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package_portable.ps1
node scripts\finalize_release.mjs
.\dist\Silune.exe --selftest --deep
.\dist\Silune.exe --check-update dist
```

`scripts\package_release.mjs` and `scripts\finalize_release.mjs` read the version from `Cargo.toml` and validate the seed against the key pinned in `src/release.rs`. `scripts\write_sha256.ps1` is the single writer for `<sha256>  <filename>` sidecars; run it again after every byte-changing step, in particular after Authenticode signing an MSI. Without a certificate, `sign_pe.ps1` skips signing (exit 0) and `write_sha256.ps1` simply rewrites the pre-signature hash, so the verification path is identical for unsigned builds.

`scripts\sign_pe.ps1` skips signing (exit 0) when neither certificate variable is set, and fails when only one is set. Inside GitHub Actions it also appends `PUPUE_SIGNED=1` (signed) or `PUPUE_SIGNED=0` (skipped) to `GITHUB_ENV`; the later verification step requires a `Valid` signature when the flag is `1`, requires the unsigned state when it is `0`, and fails if the flag is missing.

Never commit the seed, PFX or its password. The workflow reads secrets only from GitHub Secrets.

## Signing with a self-signed test certificate (local only)

For checking the pipeline without a CA certificate:

```powershell
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=Silune (TEST ONLY)" -CertStoreLocation Cert:\CurrentUser\My
$pfxPwd = ConvertTo-SecureString -String 'test-only' -AsPlainText -Force
Export-PfxCertificate -Cert $cert -FilePath "$env:TEMP\silune-test.pfx" -Password $pfxPwd | Out-Null
$env:PUPUE_WINDOWS_PFX_BASE64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:TEMP\silune-test.pfx"))
$env:PUPUE_WINDOWS_PFX_PASSWORD = 'test-only'
.\scripts\sign_pe.ps1 -Path .\target\release\pupue.exe
# for an MSI, sign it and then refresh its sidecar:
.\scripts\write_sha256.ps1 -Path .\dist\Silune-<version>-windows-x64.msi
```

A self-signed signature verifies cryptographically but is **not trusted** on other PCs; do not ship it as a trusted release. The release workflow's `Valid` check is therefore only appropriate for a publicly trusted certificate; it will reject a self-signed PFX secret. `install.ps1` also refuses a present-but-not-Valid Authenticode signature; unsigned development builds only produce a warning.

## Publishing checklist

- [ ] `LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md`, `PRIVACY.md`, `SECURITY.md`, `SUPPORT.md` present and up to date (Rust crate table and license texts match `Cargo.lock`; firmware component/version list matches `packaging/firmware_update.ini` and `assets/firmware_update/`).
- [ ] Legal review recorded for the USB Host Shield 2.0 GPL-2.0 row before a public release; that row is left unchanged from upstream sources and is not silently reclassified.
- [ ] CI green on Windows: required contexts `test` and `firmware` both pass (branch protection requires them on `master`).
- [ ] Release workflow green. Check the EXE, ZIP and MSI with their SHA-256 files, the signed release manifest, SBOM and `silune-6.mp4`. Check the Windows package names against the [website tests](site/test.mjs). No duplicate documentation assets.
- [ ] Final manifest is schema 2 and covers exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256; `--check-update dist` verifies the present MSI/ZIP/SBOM hashes; exe and MSI SHA-256 match their sidecars (the MSI sidecar was refreshed after signing); portable archive extracts and its `Silune.exe` hash matches `dist/Silune.exe`; MSI silent install/uninstall smoke passed.
- [ ] GPL/MIT notices (`LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md`) are present in the repo, MSI payload, ZIP and installed folder; `install.ps1` refuses missing sidecar/manifest and passes its hash plus additional `--check-update` checks on the extracted ZIP.
- [ ] Authenticode: `Valid` with the expected publisher when certificate secrets are configured; documented as unsigned otherwise.
- [ ] Real hardware flash smoke on a clean Windows VM + current board; notes added to `docs/engineering/STATUS.md`.
- [ ] No secrets in git history or artifacts (`git grep -i -E 'seed|password|private' -- ':!*.md'` reviewed).
