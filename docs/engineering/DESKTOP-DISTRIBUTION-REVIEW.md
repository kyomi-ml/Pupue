# Silune Windows distribution

Review status: approved

Reviewed product: 1.0.5

This decision covers only the Windows desktop package selected by `packaging/distribution.txt`. The project owner selected this scope on 2026-12-27. It records a technical packaging decision. It does not resolve the [pending review for the combined AVR bundle](DISTRIBUTION-REVIEW.md) or authorize a new bundled release.

## What was checked

- The default Cargo feature `desktop-only` compiles the desktop capabilities module. It excludes the AVR bundle, flasher, registration and legacy restore-point modules. Installing the desktop update leaves the controller and its USB identity as they were.
- The release build reported version 7.0.0, desktop only, no embedded firmware and no firmware writer. The executable passed `node scripts/check_distribution.mjs <exe>`, including comparison with the four known resource files. The Windows application retains its existing device and protocol support.
- MSI and ZIP use the explicit desktop file inventory. Historic licensing documents can remain with the documentation. The firmware tree in the source repository and its historical notices remain unchanged. The source archive is distinct from the three Windows downloads.
- Stable builds require the signed release manifest, dependency inventory, checksums and GitHub build attestations. The owner selected the unsigned Windows publisher channel. The download instructions disclose the absence of Authenticode.

## 7.1.0 desktop recheck

The trigger-only build removes the desktop movement modules and their commands. The local Windows x64 build reports 7.1.0 and passed `scripts/check_distribution.mjs` with no embedded image or firmware writer. The local installer and ZIP passed the package inventory checks. They use the current 7.1 preview and screenshots. The original source notices are retained. The channel and board firmware remain unchanged. The tagged workflow still verifies the newly built release and the public MSI separately.

## 0.8.0 Studio preview

The native Rust worker uses Windows Graphics Capture, D3D11, WASAPI and the Media Foundation codecs installed by Windows. The installer does not add a driver, audio hook, screen hook, virtual device, FFmpeg or additional codec runtime. The independent FFmpeg decoder is installed only in a temporary test directory. The Studio crate shares existing Cargo dependencies, listed in the signed SBOM. The local desktop-only EXE passed the embedded-resource and distribution checks. Studio does not require the device profile. Initial runtime evidence and limitations are in the [Studio verification report](STUDIO-TESTS.md).

## 1.0.5 desktop payload

The Windows x64 desktop-only EXE passed the embedded-resource and distribution checks for Silune 1.0.5 (Windows Installer 8.2.5). The replay ring uses in-process memory. The existing Windows bindings now also query available memory through GlobalMemoryStatusEx. Cargo dependency versions and the optional camera component are unchanged. The installer inventory includes the [updated recording guide](../STUDIO-1.0.5.md) and excludes firmware and the programmer. The release workflow checks the final MSI, twelve incoming upgrades and the published download.

## 1.0.4 desktop payload

The local Windows x64 check confirmed desktop-only Silune 1.0.4 (Windows Installer 8.2.4) without a firmware image or programmer. The release keeps the embedded optional camera component. The native tray uses Windows menus and optional theme services from System32. The save confirmation uses the existing Rust renderer and audio assets. No dependency versions changed. The [guide](../STUDIO-1.0.4.md) covers rolling replays, the notification controls and the unsigned installer. The tagged workflow checks the final installer, eleven upgrade sources and the public download.

## 1.0.3 desktop payload

The Windows x64 build passed `node scripts/check_distribution.mjs` as desktop-only 1.0.3 (Windows Installer 8.2.3). The package excludes the controller image and programmer. The board panel checks package availability on request. The camera package is still embedded and its registration remains separate. Playback uses Windows Media Foundation and WIC in the existing desktop window. The [updated guide](../STUDIO-1.0.3.md) covers the library trash, recovery, diagnostics and the unsigned installer. This patch changes no third-party dependency versions. The tagged workflow checks the final installer, ten upgrade sources and the public download.

## 1.0.2 desktop payload

The Windows x64 release binary passed `node scripts/check_distribution.mjs` as desktop-only 1.0.2, MSI version 8.2.2. The check compared the embedded camera installer against the input MSI and excluded the firmware and its writer. The camera has no entry in the recording interface. Upgrading does not register or remove that system component. The earlier Windows Server limitation remains documented. No recording control requires that component.

This patch changes navigation, shortcuts and the [local recording guide](../STUDIO-1.0.2.md). Cargo.lock updates the three application versions without adding libraries. The release executable produced 180 ordered synthetic frames and four audio tracks in the independent decoder test. Keep the unsigned publisher disclosure and require the release workflow to verify the final package, upgrade paths and published download.

## 1.0.1 desktop payload

The Windows x64 release build passed `node scripts/check_distribution.mjs` as Silune 1.0.1, desktop-only, with the expected Windows version and embedded camera installer. This selection continues to exclude the firmware image and writer. The user's installed camera and controller are not required for recording. The per-user MSI does not register a camera. The embedded component is an explicit, separate elevated operation. The [camera limitation](STUDIO-TESTS.md#candidate-101) is disclosed in the release notes.

The lockfile changes product versions only. Recording, GPU probing, compact H.264 output and AAC extraction use Windows and the existing dependencies. The optional benchmark driver, FFmpeg and comparison data are developer test tools outside the package. The file inventory includes the [new recording guide](../STUDIO-1.0.1.md). The local package fixture, dependency license checks and independent decoding of the release EXE's synthetic recording passed. The Windows publisher channel remains unsigned. The tagged build must repeat payload validation and pass installer and public download checks.

## 1.0.0 desktop payload

The Windows package retains the desktop-only selection. The release executable's distribution query and byte checks exclude the controller image and programmer. The separate camera installer is an embedded resource. Its per-machine COM registration requires an explicit request and elevation. The main per-user installation does not run it. The pre-signing check compares the embedded bytes with the exact MSI built in the same job. A negative fixture with no component and a changed component both fail.

Recording and playback use Windows Media Foundation and installed GPU codecs. No vendor encoder SDK, FFmpeg binary, browser engine, OBS executable, external plugin or codec pack ships in this installer. Native filters use the built-in declarative operations. The [notices](../../THIRD_PARTY_NOTICES.md) cover the Cargo lockfile, including the camera and local streaming dependencies. The release manifest tests check registry name and version coverage and corresponding license texts. The [test report](STUDIO-TESTS.md) separates local hardware results from untested configurations.

This review covers the technical contents of this desktop distribution. It grants no patent, platform or service rights. Keep the public installer unsigned notice unless the release policy and the exact binary signature change.

## Recheck for every tag

Run the tagged workflow and verify the actual uploaded bytes, signatures and file inventory before promoting a download. Reassess the distribution if the linked modules, supplied executable resources or package inventory change. Keep the separate review pending for any build containing a firmware image or programmer.
