# Releasing Silune

## Archive and next release

The [release archive](https://github.com/kyomi-ml/Silune/releases) lists pre-releases below 1.0 and stable releases starting at 1.0.0. For example, `v0.7.3` hosts `Silune-7.1.0-windows-x64.msi`. Windows, signed records and checksums retain the original build number. For provenance use the original ref `refs/tags/v7.1.0` and the commit in the [verification guide](docs/SILUNE-7.md#verify). Preserve archived files and signed records unchanged.

The [Studio plan](docs/SILUNE-1.0.md) uses public versions from 0.8.0. Keep the product, desktop and recording packages at the same version. The embedded camera has an independent version. Check the [Windows version map](packaging/version-map.txt) before tagging. A product version of 0.8.0 uses MSI ProductVersion 8.0.0, EXE FileVersion 8.0.0.0 and EXE ProductVersion 0.8.0.0. The UpgradeCode stays unchanged. Never rerun release workflows against renamed archive tags.

Every Studio release is first staged as a GitHub pre-release. For a 0.x build include the word Preview in the release notes. The public verification job installs the actual MSI, checks the signed manifest and decodes the silent Lab recording from the installed worker. From 1.0.5 it also verifies RAM replay with a legacy SSD profile, checks that the output folder appears only on save and decodes two overlapping clips. A successful 0.x run leaves latest unchanged. For 1.0.5, publication requires the full upgrade matrix described below. The workflow treats an HTTP 404 from the latest endpoint as an empty stable channel. Other HTTP failures abort. A failed public check returns the staged release to draft. A failed first promotion reverts the prerelease flag. Preserve the signed records from the successful workflow under the exact version in docs/releases before advancing the site.

Cargo builds `target/release/pupue.exe`. Packaging copies that binary to `dist/Silune.exe` before hashing. The metadata files `pupue.release.json` and `pupue.sbom.json` keep their established names. The [5.0.0 instructions](https://github.com/kyomi-ml/Silune/blob/v0.5.0/RELEASING.md) apply to the older package layout.

## Public downloads since build 7.0.1

Each of these builds has one public Windows x64 MSI. The workflow retains the signed final manifest, SBOM and MSI checksum as `silune-records-vX.Y.Z-<attempt>` for 14 days. After the public download passes, copy those exact three files to `docs/releases/vX.Y.Z/` on master. See [the verification steps](docs/SILUNE-7.md#verify). The [7.0.0 records](docs/releases/v7.0.0/) were preserved after the original nine-file publication.

## One-time setup

1. **Ed25519 release seed** — 64 hex chars, kept offline and added to GitHub Actions secrets as `PUPUE_RELEASE_SIGNING_KEY`. The matching public key is pinned in `src/release.rs`; `scripts/package_release.mjs` and `scripts/finalize_release.mjs` both refuse a mismatched seed. The release workflow fails in its preflight if the secret is missing or is not 64 hex characters. Back the seed up offline; if it leaks, change the pinned key, rotate the key id and publish a security advisory.
2. **Authenticode certificate** — supply a publicly trusted code-signing certificate as a password-protected PFX. Store its base64 contents in `WINDOWS_CERT_PFX_BASE64` and its password in `WINDOWS_CERT_PFX_PASSWORD`. Set both or neither. When supplied, the EXE and MSI must both have valid signatures, matching publisher certificates and timestamps. Unsigned builds are allowed only on channels without a signature requirement. Windows cannot identify the publisher of an unsigned file from the manifest or its hashes.
3. **GitHub repository** — keep the required `test` and `firmware` checks on `master`. Include `website in Chrome` in the required checks for all pull requests. The [CI workflow](.github/workflows/ci.yml) starts all three jobs even for documentation-only changes. Keep private vulnerability reporting enabled.
4. **GitHub Pages / screenshots** — optional; update README images and the release notes before public launch.
5. **Remote** — `origin` points to `https://github.com/kyomi-ml/Silune.git`; the repository is public. Push only after reviewing `git status` and `git ls-files`. Preserve all published release tags.

## Independent QA without keys

Use **Actions → Clean Windows QA build → Run workflow** on the revision to check. The [manual job](.github/workflows/clean-qa.yml) uses a fresh Windows runner, the selected revision and Cargo.lock. It checks the Rust desktop dependency graph and verifies the unsigned x64 EXE, ZIP and MSI. The summary records the revision and the three SHA-256 digests. Nothing is installed, uploaded or published. A pending distribution review does not block this job or branch CI.

To keep the unsigned packages locally, run these steps in a fresh checkout of a trusted revision on Windows x64. Install Rust with MSVC, the Windows SDK, Node.js 24 and Windows PowerShell first. The first run downloads the locked dependencies and checksum-pinned WiX toolset.

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true  # PowerShell 7.3+
.\scripts\test_native_desktop.ps1 -Preview
cargo test --locked -p silune-desktop --all-targets
./scripts/build_camera.ps1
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

The website job in [branch CI](.github/workflows/ci.yml) runs a separate Chrome instance with Playwright installed from `scripts/browser-qa/package-lock.json`. The executable and installation packages do not use the website toolchain.

```powershell
npm ci --prefix scripts/browser-qa --ignore-scripts --no-audit --no-fund
$env:SILUNE_PLAYWRIGHT = (Resolve-Path scripts/browser-qa/node_modules/playwright).Path
$env:SILUNE_CHROME = Join-Path $env:ProgramFiles 'Google/Chrome/Application/chrome.exe'
npm ci --prefix site
node site/build.mjs
node site/browser-test.mjs
```

## Public distribution review

The tagged [distribution setting](packaging/distribution.txt) selects the review record and build. Each record requires a single exact line `Review status: approved` and a documented decision by the authorized reviewer for that scope. Missing, unknown and pending decisions stop publication before signing. An approval for one channel never applies to the other.

| Distribution | Review | Build |
| --- | --- | --- |
| `desktop-only` | [Windows application](docs/engineering/DESKTOP-DISTRIBUTION-REVIEW.md) | Run `./scripts/build_camera.ps1`, then `cargo build --release --locked --features desktop-only` in the same shell. |
| `bundled` | [Application and AVR bundle](docs/engineering/DISTRIBUTION-REVIEW.md) | `cargo build --release --locked --no-default-features` |

For the desktop-only release, the workflow skips the board build and staging. Its independent firmware reproducibility job remains in CI. The bundled channel remains blocked while that review is pending. The [EXE check](scripts/check_distribution.mjs) compares the actual program version and `--distribution-info` capabilities with the selected build and checks for exact bytes of the board image, programmer, configuration and firmware manifest. Packaging checks these bytes again when preparing and finalizing the signed release. The SBOM identifies the distribution and the Windows-only manifest covers only the embedded icon and configuration under `build_inputs`. Neither installer flashes the board or changes its USB identification.

Set the repository Actions variable `SILUNE_REQUIRE_AUTHENTICODE=true` to require a trusted Windows signature on all subsequent stable releases. Alternatively enable `require_authenticode` for one manual run. A manual input cannot disable repository policy. The release fails if the certificate pair is absent when required or if the EXE or MSI does not verify as expected.

## Release steps

1. Prepare `CHANGELOG.md`, `RELEASE_NOTES.md`, both READMEs, the product, desktop and recording Cargo manifests and `Cargo.lock`. Keep the download blocks in both READMEs and `site/release.json` on the verified version until publication. The packaging job updates the copies in the installer. Start the notes with `## Silune X.Y.Z`, link only the versioned MSI and put `<!-- msi-sha256 -->` on its own line. The publication job replaces this marker with the reviewed digest. The [preflight](scripts/release_checks.ps1) rejects candidate labels, previous-release URLs and floating latest links. Specify the Windows signing status and scope of hardware tests.
2. Run the checks below and the clean QA job. For 1.0.5, wait for the [CI](.github/workflows/ci.yml) check `test` on the intended commit. It requires a clean installation, twelve independent upgrades and an upgrade to a synthetic next patch on fresh hosted Windows runners. The [source list](scripts/msi_upgrade_sources.ps1) covers all [seven archive tags](docs/RELEASE-ARCHIVE.md) and signed records for [1.0.0](docs/releases/v1.0.0/), [1.0.1](docs/releases/v1.0.1/), [1.0.2](docs/releases/v1.0.2/), [1.0.3](docs/releases/v1.0.3/) and [1.0.4](docs/releases/v1.0.4/). CI shares one unsigned QA installer as a one-day Actions artifact. Each runner compares the MSI and installed EXE with SHA-256 values from the build job. The release workflow repeats all twelve incoming upgrades with the final MSI before uploading it.

   The [upgrade test](scripts/test_msi_upgrade.ps1) checks restart, removal and rollback with synthetic profiles. The 6.0.0 path checks conflicting ZIP registration. Each 7.0.x path opens the old editor first and preserves `before-v7.0` alongside `before-v1.0.5`. All five stable paths verify that `capture-v1.json` survives byte for byte. The 1.0.1–1.0.3 fixtures include 1080p120 video, a 60-second SSD buffer and separate press and hold actions on one shortcut. The 1.0.4 fixture uses a 120-second SSD setting and a 500 ms F9 hold. The test also checks a preference change, two named presets, notes, a draft, migration to a v6 seal on a separate copy and `--restore-desktop` into an unused directory.

   The experimental camera component stays embedded. Version 1.0.2 removes its controls from the recorder. Only the disposable CI runner registers and removes the component. A Windows Server denial at `IMFVirtualCamera::Start` with `0x80070005` is a documented limitation on the [listed releases](studio/src/virtual_camera/hosted.rs). Report it as unverified delivery to calling apps.
3. After approval, tag the exact commit with `git tag vX.Y.Z` and push that tag with `git push origin vX.Y.Z`. The [release workflow](.github/workflows/release.yml) checks the source, review, version, notes and secrets. It rebuilds the editor, tests both feature configurations, checks the selected EXE and packages it. The EXE and MSI are Authenticode-signed when configured. Both Ed25519 manifests and GitHub build attestations are mandatory. The workflow rechecks the EXE, tests the MSI upgrade and exercises ZIP installation.
4. The workflow checks nine files and attests each one. The private draft contains only `Silune-X.Y.Z-windows-x64.msi`. The publisher checks the uploaded bytes against the reviewed SHA-256, verifies provenance, rejects any extra attachment and compares the release notes before making it public.
5. The release becomes public with latest promotion disabled. A separate read-only runner downloads and installs the verified MSI, validates the installed EXE and manifests and exercises the editor. Only a successful run can promote the release. Preserve the three records, synchronize the site and both READMEs following [the site guide](site/README.md), then confirm the live versioned download and latest release page.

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
- On a failed public check the Studio workflow withdraws the staged version to a draft and preserves the previous latest selection. Record the original release ID and tag, commit, body, MSI asset ID, SHA-256, attestations and previous latest ID. If a rollback API call failed, reconcile those records with GitHub before doing anything else. Keep all tags and assets intact.
- For a transient outage, verify the draft has the same ID, tag commit, notes and single MSI. Fetch that asset with authenticated access and verify its original signed digest and GitHub attestation. Confirm the previous latest selection is unchanged. Restore that exact draft as a pre-release with `draft=false`, `prerelease=true`, `make_latest=false`. Verify the IDs and digest again. Re-run the failed public verification and its dependent promotion job on the original release run. The separate manual audit never changes latest. Stop if anything differs. Ship a corrected binary under a new version.

## Published download check

The release job records the tag, source commit, signing decision and SHA-256 of all nine checked files before upload. A separate [verification job](.github/workflows/verify-published.yml) gets only read permissions. It verifies the public MSI digest, build provenance and signing policy before starting Windows Installer on a disposable machine. The installed EXE, its checksum and the SBOM must match the signed records. The verifier checks the installed payload and final manifest, version resources and native desktop interface. The full portable archive remains covered by the original build checks. No extra executables are published.

For a separate audit of an MSI release whose tag still matches the build version, first preserve the three attested files on master. Use independently reviewed 64-character hexadecimal digests for the installed EXE and MSI.

```powershell
$tag = Read-Host 'Published tag matching the build version'
$exeHash = Read-Host 'Reviewed SHA-256 for Silune.exe'
$msiHash = Read-Host 'Reviewed SHA-256 for the corresponding Windows x64 MSI'
gh workflow run verify-published.yml --ref $tag -f "exe_sha256=$exeHash" -f "msi_sha256=$msiHash"
gh run list --workflow verify-published.yml --branch $tag --limit 3
```

The [manual check](https://github.com/kyomi-ml/Silune/actions/workflows/verify-published.yml) uses the workflow at the selected tag. Historical v6.0.0 checks use EXE and ZIP digests. The original v7.0.0 workflow expected the full bundle before its download list was reduced. For an emergency release dispatched from master, re-run the failed jobs on the original release run to preserve the trusted source revision and digests.
`scripts/sign_pe.ps1` records `PUPUE_SIGNED=1` after signing or `PUPUE_SIGNED=0` when the certificate is absent. The release compares this output to the decision made before building. It requires `Valid` for both signatures in signed mode and `NotSigned` for both in unsigned mode. Unexpected signature states stop publication.
For the [5.0.0 archive](docs/engineering/QA-5.0.0.md), explicitly run `gh workflow run verify-published.yml --ref master -f archive_5=true` without hashes. This selects the pinned 5.0.0 hashes and historical UI test. A branch push runs only the local workflow regression tests. Run `pwsh -NoProfile -File scripts/test_published_workflow.ps1` to exercise the selection rules offline.

## Manifest stages

`scripts/package_release.mjs` signs a payload-stage schema 3 manifest covering `Silune.exe`, `Silune.exe.sha256` and `pupue.sbom.json`; that manifest is embedded in the MSI and ZIP so `install.ps1` can verify the payload. A container cannot contain a signed hash of itself. After the MSI is signed/re-hashed and the ZIP is built, `scripts/finalize_release.mjs` replaces `dist/pupue.release.json` with the final schema 3 manifest covering exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256. Archive that final manifest in `docs/releases/vX.Y.Z/` and verify it with `--check-update dist`. The release has only one MSI asset. Do not rebuild the MSI/ZIP after finalization. `install.ps1` in an extracted ZIP or MSI installation uses the embedded payload-stage manifest, which legitimately does not list the container itself.

## Manual local release (no CI)

Use a clean checkout and a private staging directory. This sequence creates local packages only. Keep the signing seed in a protected store. Use the same distribution setting as the reviewed release.

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked --all-targets
./scripts/build_camera.ps1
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
- [ ] Release workflow green, including the draft, public downloads and latest verification. Check the EXE, ZIP and MSI with their SHA-256 files, the signed release manifest, SBOM and archived `silune-short.mp4`. Check the Windows package names against the [website tests](site/test.mjs). No duplicate documentation assets.
- [ ] Final manifest is schema 3 and covers exe, exe.sha256, SBOM, MSI, MSI.sha256, ZIP and ZIP.sha256; `--check-update dist` verifies the present MSI/ZIP/SBOM hashes; exe and MSI SHA-256 match their sidecars (the MSI sidecar was refreshed after signing); portable archive extracts and its `Silune.exe` hash matches `dist/Silune.exe`; MSI silent install/uninstall smoke passed.
- [ ] GPL/MIT notices (`LICENSE`, `LICENSE-MIT-PUPUE.txt`, `LICENSE-UNIBOT-GPL-3.0.txt`, `NOTICE-UNIBOT.md`, `THIRD_PARTY_NOTICES.md`) are present in the repo, MSI payload, ZIP and installed folder; `install.ps1` refuses missing sidecar/manifest and passes its hash plus additional `--check-update` checks on the extracted ZIP.
- [ ] Authenticode is `Valid` with matching publisher and timestamps when configured. A permitted unsigned build is documented as unsigned.
- [ ] Record the actual scope of hardware checks in `docs/engineering/STATUS.md`. For desktop-only changes keep the installed firmware untouched and report any untested paths.
- [ ] No secrets in git history or artifacts (`git grep -i -E 'seed|password|private' -- ':!*.md'` reviewed).
