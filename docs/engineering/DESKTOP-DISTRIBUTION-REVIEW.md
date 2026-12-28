# Silune 7.0.0 Windows distribution

Review status: approved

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

## Recheck for every tag

Run the tagged workflow and verify the actual uploaded bytes, signatures and file inventory before promoting a download. Reassess the distribution if the linked modules, supplied executable resources or package inventory change. Keep the separate review pending for any build containing a firmware image or programmer.
