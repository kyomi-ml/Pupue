# Releasing Silune

This guide covers local QA and publication of a signed Silune manifest. Substitute the current package version for X.Y.Z. Preserve previously published tags and assets.

Cargo builds `target/release/pupue.exe`. Packaging copies that binary to `dist/Silune.exe` before hashing. The metadata files `pupue.release.json` and `pupue.sbom.json` keep their established names. The [5.0.0 instructions](https://github.com/kyomi-ml/Silune/blob/v5.0.0/RELEASING.md) apply to the older package layout.

## Public download for v7.0.0

The [published release](https://github.com/kyomi-ml/Silune/releases/tag/v7.0.0) retains only the original Windows x64 MSI. The [release workflow](https://github.com/kyomi-ml/Silune/actions/runs/52111566175) verified the full build before the download list was reduced. The tagged guides and the guides inside the original installer predate this change. Use the [current MSI verification steps](docs/SILUNE-7.md#verify) and [preserved metadata](docs/releases/v7.0.0/) for this release. The full-bundle verification below requires all nine build artifacts and cannot be rerun against the reduced public list.

## One-time setup

1. **Ed25519 release seed** — 64 hex chars, kept offline and added to GitHub Actions secrets as `PUPUE_RELEASE_SIGNING_KEY`. The matching public key is pinned in `src/release.rs`; `scripts/package_release.mjs` and `scripts/finalize_release.mjs` both refuse a mismatched seed. The release workflow fails in its preflight if the secret is missing or is not 64 hex characters. Back the seed up offline; if it leaks, change the pinned key, rotate the key id and publish a security advisory.
2. **Authenticode certificate** — supply a publicly trusted code-signing certificate as a password-protected PFX. Store its base64 contents in `WINDOWS_CERT_PFX_BASE64` and its password in `WINDOWS_CERT_PFX_PASSWORD`. Set both or neither. When supplied, the EXE and MSI must both have valid signatures, matching publisher certificates and timestamps. Unsigned builds are allowed only on channels without a signature requirement. Windows cannot identify the publisher of an unsigned file from the manifest or its hashes.
3. **GitHub repository** — keep the required `test` and `firmware` checks on `master`. Include `editor and site in Chrome` in the required checks for all pull requests. The [CI workflow](.github/workflows/ci.yml) starts all three jobs even for documentation-only changes. Keep private vulnerability reporting enabled.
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
cargo build --release --locked --bin pupue --features desktop-only
node scripts/check_distribution.mjs
powershell.exe -NoProfile -File scripts/build_silune_qa.ps1 -Exe .\target\release\pupue.exe
```

The result lives in `dist/Silune-<version>-QA` with `SHA256SUMS.txt`. Existing QA directories are preserved. Compare the package versions, verified contents, test results and checksums from the same run. Compiler versions, Windows resources, MSI identifiers and archive timestamps can change digests across builds.

**The QA MSI replaces the installed version and uses its profile.** Keep it on disposable machines. The MSI and ZIP names include `-QA-`. The QA folder and `Silune.exe` keep their usual names. To preview, close existing Silune sessions and run the following command in PowerShell from the repository root. It opens the offline editor with a new temporary profile and prints that folder's location. The temporary data is retained for inspection. Running the EXE normally can select the regular profile.

```powershell
$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
.\scripts\preview_silune.ps1 -Exe ".\dist\Silune-$version-QA\Silune.exe"
```

All four package layouts use the same [document and media list](scripts/install_files.ps1). QA contains the EXE, its checksum and the shared documents, images, notices and film. Public packages add the signed payload manifest, SBOM and installer scripts under `scripts/`. The public ZIP repeats those scripts at its root for direct use. The [builder](scripts/package_checks.ps1) checks every file in each ZIP by name and SHA-256 and compares all MSI file paths and sizes with their sources.

The independent browser job in [branch CI](.github/workflows/ci.yml) generates its own Rust fixture. It runs both offline test suites with Chrome and Playwright installed from the isolated `scripts/browser-qa/package-lock.json`. To repeat those checks locally, follow the [fixture steps](frontend/README.md#offline-design-preview) and then run the commands below.

```powershell
npm ci --prefix scripts/browser-qa --ignore-scripts --no-audit --no-fund
$env:SILUNE_PLAYWRIGHT = (Resolve-Path scripts/browser-qa/node_modules/playwright).Path
$env:SILUNE_CHROME = Join-Path $env:ProgramFiles 'Google/Chrome/Application/chrome.exe'
node frontend/browser-test.mjs $env:SILUNE_TEST_SCHEMA
node frontend/lab-browser-test.mjs $env:SILUNE_TEST_SCHEMA
node frontend/vault-browser-test.mjs $env:SILUNE_TEST_SCHEMA
node frontend/motion-test.mjs (Join-Path $env:TEMP 'Silune-preview.html')
node site/build.mjs
node site/browser-test.mjs
```

## Public distribution review

The tagged [distribution setting](packaging/distribution.txt) selects the review record and build. Each record requires a single exact line `Review status: approved` and a documented decision by the authorized reviewer for that scope. Missing, unknown and pending decisions stop publication before signing. An approval for one channel never applies to the other.

| Distribution | Review | Build |
| --- | --- | --- |
| `desktop-only` | [Windows application](docs/engineering/DESKTOP-DISTRIBUTION-REVIEW.md) | `cargo build --release --locked --features desktop-only` |
| `bundled` | [Application and AVR bundle](docs/engineering/DISTRIBUTION-REVIEW.md) | `cargo build --release --locked --no-default-features` |

For the desktop-only release, the workflow skips the board build and staging. Its independent firmware reproducibility job remains in CI. The bundled channel remains blocked while that review is pending. The [EXE check](scripts/check_distribution.mjs) compares the actual program version and `--distribution-info` capabilities with the selected build and checks for exact bytes of the board image, programmer, configuration and firmware manifest. Packaging checks these bytes again when preparing and finalizing the signed release. The SBOM identifies the distribution and the Windows-only manifest covers only the embedded icon and configuration under `build_inputs`. Neither installer flashes the board or changes its USB identification.

Set the repository Actions variable `SILUNE_REQUIRE_AUTHENTICODE=true` to require a trusted Windows signature on all subsequent stable releases. Alternatively enable `require_authenticode` for one manual run. A manual input cannot disable repository policy. The release fails if the certificate pair is absent when required or if the EXE or MSI does not verify as expected.

## Release steps

1. Prepare `CHANGELOG.md`, `RELEASE_NOTES.md`, both READMEs, `assets/app.rc`, `Cargo.toml` and `Cargo.lock`. The release heading starts with `## Silune X.Y.Z`. Include three direct GitHub download URLs under `/kyomi-ml/Silune/releases/download/vX.Y.Z/` for the MSI, ZIP and EXE. The [preflight](scripts/release_checks.ps1) rejects candidate labels, previous-release URLs and floating latest links in the notes. Specify the actual Windows signing status and scope of hardware tests.
2. Run the checks below and the clean QA job. The hosted MSI test deliberately installs earlier releases. The 6.0.0 route tries a conflicting ZIP registration, upgrades the MSI and opens the actual editor twice on the same synthetic profile. It verifies all checksums in `upgrade-backups/before-v<major>.<minor>`, confirms the first snapshot survives a preference change and runs `--restore-desktop` into an unused directory. It compares all portable settings, two named presets, notes and the draft before uninstall and rollback.
3. After approval, tag the exact commit with `git tag vX.Y.Z` and push that tag with `git push origin vX.Y.Z`. The [release workflow](.github/workflows/release.yml) checks the source, review, version, notes and secrets. It rebuilds the editor, tests both feature configurations, checks the selected EXE and packages it. The EXE and MSI are Authenticode-signed when configured. Both Ed25519 manifests and GitHub build attestations are mandatory. The workflow rechecks the EXE, tests the MSI upgrade and exercises ZIP installation.
4. The workflow creates a private GitHub draft, uploads exactly nine files and downloads all of them through the [release assets API](https://docs.github.com/en/rest/releases/assets#get-a-release-asset). It compares the asset set, GitHub digests, downloaded hashes, provenance and release notes before publishing. The files are `Silune.exe`, `Silune-X.Y.Z-windows-x64.msi`, `Silune-X.Y.Z-windows-x64.zip`, their three matching `.sha256` files, `pupue.release.json`, `pupue.sbom.json` and `silune-6.mp4`.
5. The release becomes public with [`make_latest` disabled](https://docs.github.com/en/rest/releases/releases#update-a-release). A separate read-only runner verifies all public downloads and exercises the editor. Only after success does the final job promote this release and verify the resulting latest pointer. Check the versioned download links, site record and release page before announcing it.

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets --features desktop-only
cargo test --locked --all-targets --no-default-features
node --test scripts/release_manifest.test.mjs
pwsh -NoProfile -File scripts/test_published_workflow.ps1
powershell -NoProfile -File scripts/test_install_ownership.ps1
powershell -NoProfile -File scripts/test_package_payload.ps1
```

## Recovery

- For failed draft checks, preserve the draft and inspect its contents. The existing stable release stays in place. The workflow refuses a duplicate tag in either drafts or public releases. Resolve the cause and have an authorized maintainer handle the failed draft before retrying.
- For an unpublished tag without an existing release or draft, dispatch `gh workflow run release.yml --ref vX.Y.Z`. To retry after a workflow-only correction, use `gh workflow run release.yml --ref master -f release_tag=vX.Y.Z`. The job checks ancestry and restricts differences to the release workflow, this guide, both READMEs, release notes, logo and two preview files. Application and packaging sources come from the tag. The attestation identifies the invoking revision.
- A public verification failure leaves the versioned downloads public. Hold announcements and updates to website download links. The [publication script](scripts/publish_release.ps1) checks the previous latest ID and restores it if this run moved it. It refuses to overwrite a different release selected independently. If API access failed during recovery, compare the recorded release IDs with the current public page before deciding on a manual repair. Preserve all published tags and assets.
- Once a transient public check failure has been resolved, re-run the failed public verification and the dependent latest job on the original release run. A separate manual audit never changes latest. Correct a broken public binary with a new version.

## Published download check

The release job records the tag, source commit, signing decision and SHA-256 of all nine checked files before upload. After publication it [calls the verification workflow](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows) directly on a separate read-only runner. This avoids relying on a new [event generated by the workflow token](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow). The runner checks out the original tagged UI test and compares every download to its pre-upload digest. Each GitHub attestation must match the repository, release workflow, invoking source revision and source ref. The verifier then compares both EXEs, checks the Windows file version and signing policy, validates the final signed manifest and exercises the downloaded editor. No publication credentials are passed to the executable.

For a separate audit of a normal tag release, supply the independently reviewed EXE and ZIP digests. Each value must contain 64 hexadecimal digits without a filename or prefix.

```powershell
$tag = Read-Host 'Published tag, e.g. v7.0.0'
$exeHash = Read-Host 'Reviewed SHA-256 for Silune.exe'
$zipHash = Read-Host 'Reviewed SHA-256 for the corresponding Windows x64 ZIP'
gh workflow run verify-published.yml --ref $tag -f "exe_sha256=$exeHash" -f "zip_sha256=$zipHash"
gh run list --workflow verify-published.yml --branch $tag --limit 3
```

A [manual check](https://github.com/kyomi-ml/Silune/actions/workflows/verify-published.yml) takes its workflow from the selected tag. The original v6.0.0 check still covers EXE and ZIP. Tags carrying the current workflow also verify the attestations of all nine downloads. An emergency release dispatched from master has a different attestation. Use **Re-run failed jobs** on the original release run for its post-upload check to preserve the trusted source revision and digests. The release preflight rejects existing releases and drafts.
`scripts/sign_pe.ps1` records `PUPUE_SIGNED=1` after signing or `PUPUE_SIGNED=0` when the certificate is absent. The release compares this output to the decision made before building. It requires `Valid` for both signatures in signed mode and `NotSigned` for both in unsigned mode. Unexpected signature states stop publication.
For the [5.0.0 archive](docs/engineering/QA-5.0.0.md), explicitly run `gh workflow run verify-published.yml --ref master -f archive_5=true` without hashes. This selects the pinned 5.0.0 hashes and historical UI test. A branch push runs only the local workflow regression tests. Run `pwsh -NoProfile -File scripts/test_published_workflow.ps1` to exercise the selection rules offline.

## Manifest stages

`scripts/package_release.mjs` signs a payload-stage schema 2 manifest covering `Silune.exe`, `Silune.exe.sha256` and `pupue.sbom.json`; that manifest is embedded in the MSI and ZIP so `install.ps1` can verify the payload. A container cannot contain a signed hash of itself. After the MSI is signed/re-hashed and the ZIP is built, `scripts/finalize_release.mjs` replaces `dist/pupue.release.json` with the final schema 2 manifest covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256. Only that final manifest is the published release asset and is used by `--check-update dist`; do not rebuild the MSI/ZIP after finalization. `install.ps1` in an extracted ZIP or MSI installation uses the embedded payload-stage manifest, which legitimately does not list the container itself.

## Manual local release (no CI)

Use a clean checkout and a private staging directory. This sequence creates local packages only. Keep the signing seed in a protected store. Use the same distribution setting as the reviewed release.

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release --locked --features desktop-only
node scripts/check_distribution.mjs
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

Never commit the seed, PFX or its password. The workflow reads secrets only from GitHub Secrets. The finalizer also checks that the signed payload, channel, SBOM and version still match the initial packaging step.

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
- [ ] The review for the selected channel covers the exact revision. For the bundled channel this must include the USB Host Shield 2.0 decision.
- [ ] Windows CI passed. Verify the required `test` and `firmware` checks, the browser job and an independent QA build.
- [ ] Release workflow green, including the draft, public downloads and latest verification. Check the EXE, ZIP and MSI with their SHA-256 files, the signed release manifest, SBOM and `silune-6.mp4`. Check the Windows package names against the [website tests](site/test.mjs). No duplicate documentation assets.
- [ ] Final manifest is schema 2 and covers exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256; `--check-update dist` verifies the present MSI/ZIP/SBOM hashes; exe and MSI SHA-256 match their sidecars (the MSI sidecar was refreshed after signing); portable archive extracts and its `Silune.exe` hash matches `dist/Silune.exe`; MSI silent install/uninstall smoke passed.
- [ ] GPL/MIT notices (`LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md`) are present in the repo, MSI payload, ZIP and installed folder; `install.ps1` refuses missing sidecar/manifest and passes its hash plus additional `--check-update` checks on the extracted ZIP.
- [ ] Authenticode is `Valid` with matching publisher and timestamps when configured. A permitted unsigned build is documented as unsigned.
- [ ] Record the actual scope of hardware checks in `docs/engineering/STATUS.md`. For desktop-only changes keep the installed firmware untouched and report any untested paths.
- [ ] No secrets in git history or artifacts (`git grep -i -E 'seed|password|private' -- ':!*.md'` reviewed).
