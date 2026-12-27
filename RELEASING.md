# Releasing Silune

This guide covers local QA and publication of a signed Silune manifest. Substitute the current package version for X.Y.Z. Preserve previously published tags and assets.

Cargo builds `target/release/pupue.exe`. Packaging copies that binary to `dist/Silune.exe` before hashing. The metadata files `pupue.release.json` and `pupue.sbom.json` keep their established names. The [5.0.0 instructions](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASING.md) apply to the older package layout.

## One-time setup

1. **Ed25519 release seed** — 64 hex chars, kept offline and added to GitHub Actions secrets as `PUPUE_RELEASE_SIGNING_KEY`. The matching public key is pinned in `src/release.rs`; `scripts/package_release.mjs` and `scripts/finalize_release.mjs` both refuse a mismatched seed. The release workflow fails in its preflight if the secret is missing or is not 64 hex characters. Back the seed up offline; if it leaks, change the pinned key, rotate the key id and publish a security advisory.
2. **Authenticode certificate** — supply a publicly trusted code-signing certificate as a password-protected PFX. Store its base64 contents in `WINDOWS_CERT_PFX_BASE64` and its password in `WINDOWS_CERT_PFX_PASSWORD`. Set both or neither. When supplied, both packages must have a valid signature. Unsigned builds are allowed only on channels without a signature requirement. Windows cannot identify the publisher of an unsigned file from the manifest or its hashes.
3. **GitHub repository** — branch protection for `master` requires the `test` and `firmware` check runs (already configured); keep it enabled, enable private vulnerability reporting, and optionally add environments/branch protection for `v*` tags. The working branch is `master`; `.github/workflows/ci.yml` runs on pushes to every branch (including feature branches), on pull requests and on manual dispatch.
4. **GitHub Pages / screenshots** — optional; update README images and the release notes before public launch.
5. **Remote** — `origin` points to `https://github.com/kyomi-ml/Silune.git`; the repository is public. Push only after reviewing `git status` and `git ls-files`. Preserve all published release tags.

## Independent QA without keys

Use **Actions → Clean Windows QA build → Run workflow** on the revision to check. The [manual job](.github/workflows/clean-qa.yml) uses a fresh Windows runner, the selected commit and both package lockfiles. It regenerates and compares the embedded editor, exercises the frontend tests and verifies the unsigned x64 EXE, ZIP and MSI. The summary records the revision and the three SHA-256 digests. Nothing is installed, uploaded or published. A pending distribution review does not block this job or branch CI.

To keep the unsigned packages locally, run these steps in a fresh checkout of a trusted revision on Windows x64. Install Rust with MSVC, the Windows SDK, Node.js 24 and Windows PowerShell first. The first run downloads the locked dependencies and checksum-pinned WiX toolset.

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true  # PowerShell 7.3+
npm ci --prefix frontend
npm run build --prefix frontend
git diff --exit-code -- frontend/silune.html frontend/LICENSES.txt
node --test (Get-ChildItem frontend -File -Filter '*.test.mjs').FullName
cargo build --release --locked --bin pupue
powershell.exe -NoProfile -File scripts/build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

The result lives in `dist/Silune-<version>-QA` with `SHA256SUMS.txt`. Existing QA directories are preserved. Compare the package versions, verified contents, test results and checksums from the same run. Compiler versions, Windows resources, MSI identifiers and archive timestamps can change digests across builds.

The independent browser job in [branch CI](.github/workflows/ci.yml) generates its own Rust fixture. It runs both offline test suites with Chrome and Playwright installed from the isolated `scripts/browser-qa/package-lock.json`. To repeat those checks locally, follow the [fixture steps](frontend/README.md#offline-design-preview) and then run the commands below.

```powershell
npm ci --prefix scripts/browser-qa --ignore-scripts --no-audit --no-fund
$env:SILUNE_PLAYWRIGHT = (Resolve-Path scripts/browser-qa/node_modules/playwright).Path
$env:SILUNE_CHROME = Join-Path $env:ProgramFiles 'Google/Chrome/Application/chrome.exe'
node frontend/browser-test.mjs $env:SILUNE_TEST_SCHEMA
node frontend/motion-test.mjs (Join-Path $env:TEMP 'Silune-preview.html')
node site/build.mjs
node site/browser-test.mjs
```

## Public distribution review

Before tagging, check [the distribution review record](docs/engineering/DISTRIBUTION-REVIEW.md) for the actual components being distributed. The stable release workflow requires exactly one status line, `Review status: approved`, in that tagged document. A missing, pending or ambiguous status stops publication before signing. An authorized reviewer must first document the decision and supporting sources. The workflow cannot establish license compatibility by itself.

Set the repository Actions variable `SILUNE_REQUIRE_AUTHENTICODE=true` to require a trusted Windows signature on all subsequent stable releases. Alternatively enable `require_authenticode` for one manual run. A manual input cannot disable repository policy. The release fails if the certificate pair is absent when required or if the EXE or MSI does not verify as expected.

## Release steps

1. Update `CHANGELOG.md`, `RELEASE_NOTES.md`, the Windows resources in `assets/app.rc` and the version in `Cargo.toml` / `Cargo.lock`. `scripts/package_release.mjs` and `scripts/finalize_release.mjs` read the version from the `[package]` section of `Cargo.toml` and derive the manifest, SBOM and MSI/ZIP filenames from it. The public check derives its target from the selected tag and the package version. The workflow checks the manifest and SBOM versions against the tag and fails if they differ.
2. Run locally: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `cargo build --release`, export the signing seed, then `node scripts\package_release.mjs`, `powershell -File scripts\build_msi.ps1` (downloads checksum-pinned WiX 3.14.1 to `%TEMP%` on first run), optional MSI Authenticode signing followed by `scripts\write_sha256.ps1`, `powershell -File scripts\package_portable.ps1` and `node scripts\finalize_release.mjs`. Verify with `--selftest --deep` and `--check-update dist` (the commands are listed under “Manual local release”).
3. Optional firmware check: `python scripts/stage_firmware_update.py` must leave the pinned manifest hash consistent with `assets/firmware_update/`. Both the CI `firmware` job and the release workflow rebuild the firmware and fail if staging changes any tracked file under `assets/firmware_update/` or `src/firmware_update.rs`.
4. Commit the clean tree, tag the release commit `vX.Y.Z` (tag must be `v` + the exact `Cargo.toml` package version) and push the tag: `git tag vX.Y.Z` then `git push origin vX.Y.Z`. A `v*` tag push runs `.github/workflows/release.yml`. It checks the tag/version pair and secrets, runs `cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings`, stages firmware, tests, builds `target/release/pupue.exe`, optionally Authenticode-signs the exe, runs `package_release.mjs` (payload manifest), builds `dist/Silune-<version>-windows-x64.msi`, optionally Authenticode-signs it, **recomputes `.msi.sha256` with `scripts/write_sha256.ps1` after signing**, builds the ZIP plus `.sha256`, runs `finalize_release.mjs` (final Ed25519 manifest covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP, ZIP.sha256), runs `--selftest --deep` and `--check-update dist`, verifies hashes/signature state/ZIP+MSI GPL payload, smoke-tests the MSI and the portable `install.ps1`, attests build provenance for the artifacts, manifest, SBOM and sidecars, and publishes the GitHub Release with `RELEASE_NOTES.md` as its body.
5. The release includes `silune-6.mp4` for the preview and these package files — `Silune.exe` + `.sha256`, `pupue.release.json`, `pupue.sbom.json`, `Silune-<version>-windows-x64.zip` + `.sha256`, `Silune-<version>-windows-x64.msi` + `.sha256`. Documentation lives in the repository, inside the ZIP/MSI, and in the release notes; do not upload duplicate docs as release assets. The ZIP additionally contains `README.md`, `README.en.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `PERFORMANCE.md`, `SUPPORT.md`, `THIRD_PARTY_NOTICES.md`, `LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, the docs and screenshots, and `install.ps1`, `install.cmd`, `uninstall.ps1`, `uninstall.cmd`.
6. To retry an unpublished release with the original workflow, dispatch on the tag using `gh workflow run release.yml --ref vX.Y.Z`. If the workflow itself needs a fix, merge it into `master` and run `gh workflow run release.yml --ref master -f release_tag=vX.Y.Z`. This preserves the tag. The job checks ancestry and restricts differences to the release workflow, this guide, both READMEs, release notes, logo and two preview files. It builds the executable from the tagged tree and takes the reviewed presentation from the dispatch commit before packaging. The attestation identifies that workflow commit. Verify the archive's video against the standalone MP4 and inspect the release page before announcing it.
7. Verify the workflow output: download all assets, compare `Silune.exe`, portable-zip and MSI hashes with their `.sha256` files, run `Silune.exe --check-update <folder-with-release-json>` (on `dist` it verifies every listed file that is present, including MSI/ZIP/SBOM), and check `Get-AuthenticodeSignature` on exe and MSI (the workflow requires `Valid` when signed; unsigned builds report `NotSigned`). Extract the zip and check `install.cmd`; it carries the exe, sidecar, manifest, SBOM, GPL/MIT notices, docs and install/uninstall scripts, and `install.ps1` refuses to run without `Silune.exe.sha256` and `pupue.release.json`. For the MSI, check a silent per-user install to a temp `INSTALLFOLDER` with `ADDLOCAL=MainFeature`, then uninstall; the installed folder must contain the GPL/MIT notice files.
8. Confirm the public release page lists the correct version, migration instructions, hardware test scope, download links and film. Check the [automatic download verification](#published-download-check) on the fresh Windows runner. If it fails after upload, the release is already public. Inspect the reported files, preserve the original release, and hold announcements until resolved.

## Published download check

The release job records the tag, source commit, signing decision and SHA-256 of all nine checked files before upload. After publication it [calls the verification workflow](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows) directly on a separate read-only runner. This avoids relying on a new [event generated by the workflow token](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow). The runner checks out the original tagged UI test and compares every download to its pre-upload digest. Each GitHub attestation must match the repository, release workflow, invoking source revision and source ref. The verifier then compares both EXEs, checks the Windows file version and signing policy, validates the final signed manifest and exercises the downloaded editor. No publication credentials are passed to the executable.

For a separate audit of a normal tag release, supply the independently reviewed EXE and ZIP digests from step 7. Each value must contain 64 hexadecimal digits without a filename or prefix.

```powershell
$tag = Read-Host 'Published tag, e.g. v6.0.1'
$exeHash = Read-Host 'Reviewed SHA-256 for Silune.exe'
$zipHash = Read-Host 'Reviewed SHA-256 for the corresponding Windows x64 ZIP'
gh workflow run verify-published.yml --ref $tag -f "exe_sha256=$exeHash" -f "zip_sha256=$zipHash"
gh run list --workflow verify-published.yml --branch $tag --limit 3
```

A [manual check](https://github.com/kyomi-ml/Silune/actions/workflows/verify-published.yml) takes its workflow from the selected tag. The original v6.0.0 check still covers EXE and ZIP. Tags carrying the current workflow also verify the attestations of all nine downloads. An emergency release dispatched from master has a different attestation. Use **Re-run failed jobs** on the original release run for its post-upload check to preserve the trusted source revision and digests. The release preflight rejects an existing public version.
`scripts/sign_pe.ps1` records `PUPUE_SIGNED=1` after signing or `PUPUE_SIGNED=0` when the certificate is absent. The release compares this output to the decision made before building. It requires `Valid` for both signatures in signed mode and `NotSigned` for both in unsigned mode. Unexpected signature states stop publication.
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
- [ ] The [distribution review](docs/engineering/DISTRIBUTION-REVIEW.md) records the source-backed decision for USB Host Shield 2.0. The status has been confirmed for the exact revision being tagged.
- [ ] Windows CI passed. Verify the required `test` and `firmware` checks, the browser job and an independent QA build.
- [ ] Release workflow green. Check the EXE, ZIP and MSI with their SHA-256 files, the signed release manifest, SBOM and `silune-6.mp4`. Check the Windows package names against the [website tests](site/test.mjs). No duplicate documentation assets.
- [ ] Final manifest is schema 2 and covers exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256; `--check-update dist` verifies the present MSI/ZIP/SBOM hashes; exe and MSI SHA-256 match their sidecars (the MSI sidecar was refreshed after signing); portable archive extracts and its `Silune.exe` hash matches `dist/Silune.exe`; MSI silent install/uninstall smoke passed.
- [ ] GPL/MIT notices (`LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md`) are present in the repo, MSI payload, ZIP and installed folder; `install.ps1` refuses missing sidecar/manifest and passes its hash plus additional `--check-update` checks on the extracted ZIP.
- [ ] Authenticode: `Valid` with the expected publisher when certificate secrets are configured; documented as unsigned otherwise.
- [ ] Record the actual scope of hardware checks in `docs/engineering/STATUS.md`. For desktop-only changes keep the installed firmware untouched and report any untested paths.
- [ ] No secrets in git history or artifacts (`git grep -i -E 'seed|password|private' -- ':!*.md'` reviewed).
