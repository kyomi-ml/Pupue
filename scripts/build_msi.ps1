[CmdletBinding()]
param(
    [string]$DistDir,
    [string]$WixDir = (Join-Path $env:TEMP 'pupue-wix314'),
    [string]$Version
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $DistDir) { $DistDir = Join-Path $root 'dist' }
$DistDir = [IO.Path]::GetFullPath($DistDir)
$sourceExe = Join-Path $DistDir 'Silune.exe'
# Cargo retains its original binary target. Stage only one executable in the MSI.
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) {
    $sourceExe = Join-Path $DistDir 'pupue.exe'
    if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) { throw "Build the release first." }
    if (Test-Path -LiteralPath (Join-Path $DistDir 'pupue.release.json')) { throw 'Repackage the signed payload with Silune.exe first.' }
}

if (-not $Version) {
    $manifestPath = Join-Path $DistDir 'pupue.release.json'
    if (Test-Path -LiteralPath $manifestPath) {
        $Version = [string](Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json).version
    } else {
        $cargo = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw
        if ($cargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Cannot read package version from Cargo.toml.' }
        $Version = $Matches[1]
    }
}
if ($Version -notmatch '^\d+\.\d+\.\d+(\.\d+)?$') { throw "Invalid MSI product version: $Version" }

$wixSha = '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31'
$wixUrl = 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip'
$candle = Join-Path $WixDir 'candle.exe'
$light = Join-Path $WixDir 'light.exe'
$heat = Join-Path $WixDir 'heat.exe'
if (-not (Test-Path -LiteralPath $candle -PathType Leaf) -or -not (Test-Path -LiteralPath $light -PathType Leaf)) {
    $zip = Join-Path $env:TEMP 'wix314-binaries.zip'
    $haveZip = $false
    if (Test-Path -LiteralPath $zip) {
        $haveZip = ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -eq $wixSha)
        if (-not $haveZip) { Remove-Item -LiteralPath $zip -Force }
    }
    if (-not $haveZip) {
        for ($attempt = 1; $attempt -le 4; $attempt++) {
            & curl.exe -L --fail --silent --show-error --retry 2 --retry-delay 2 -o $zip $wixUrl
            if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $zip)) {
                if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -eq $wixSha) { $haveZip = $true; break }
            }
            Start-Sleep -Seconds (2 * $attempt)
        }
    }
    if (-not $haveZip) { throw 'Could not download WiX 3.14.1 binaries (or checksum mismatch).' }
    New-Item -ItemType Directory -Path $WixDir -Force | Out-Null
    Expand-Archive -LiteralPath $zip -DestinationPath $WixDir -Force
}
if (-not (Test-Path -LiteralPath $candle -PathType Leaf)) { throw "candle.exe missing in $WixDir" }
if (-not (Test-Path -LiteralPath $light -PathType Leaf)) { throw "light.exe missing in $WixDir" }
if (-not (Test-Path -LiteralPath $heat -PathType Leaf)) { throw "heat.exe missing in $WixDir" }

$tempRoot = Join-Path $env:TEMP ('pupue-msi-build-' + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $tempRoot 'payload'
$work = Join-Path $tempRoot 'work'
$msi = Join-Path $DistDir ("Silune-$Version-windows-x64.msi")
New-Item -ItemType Directory -Path $stage, $work -Force | Out-Null
try {
    Copy-Item -LiteralPath $sourceExe -Destination (Join-Path $stage 'Silune.exe')
    foreach ($name in @('Silune.exe.sha256', 'pupue.release.json', 'pupue.sbom.json')) {
        $src = Join-Path $DistDir $name
        if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $stage $name) -Force }
    }
    foreach ($name in @('LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md', 'THIRD_PARTY_NOTICES.md')) {
        if (-not (Test-Path -LiteralPath (Join-Path $root $name) -PathType Leaf)) { throw "Required license/notice file is missing: $name" }
    }
    foreach ($name in @('LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md', 'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md', 'PRIVACY.md', 'SUPPORT.md', 'CONTRIBUTING.md', 'PERFORMANCE.md', 'THIRD_PARTY_NOTICES.md')) {
        $src = Join-Path $root $name
        if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $stage $name) -Force }
    }
    foreach ($src in @((Join-Path $root 'docs'), (Join-Path $root 'assets\branding'))) {
        if (Test-Path -LiteralPath $src) {
            $rel = $src.Substring($root.Length).TrimStart('\')
            $dst = Join-Path $stage $rel
            New-Item -ItemType Directory -Path (Split-Path -Parent $dst) -Force | Out-Null
            Copy-Item -LiteralPath $src -Destination $dst -Recurse -Force
        }
    }
    # The archived guide uses PNGs. Its old GIF and film do not belong in Silune 6.
    $screens = Join-Path $root 'assets\screenshots'
    if (Test-Path -LiteralPath $screens -PathType Container) {
        $dest = New-Item -ItemType Directory -Path (Join-Path $stage 'assets\screenshots') -Force
        Get-ChildItem -LiteralPath $screens -File -Filter '*.png' | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination $dest.FullName
        }
    }
    # Only the reduced local QA tree omits the media directory. A release must
    # contain all current README assets and the notices at their documented paths.
    if ((Test-Path -LiteralPath (Join-Path $root 'media') -PathType Container) -or
        (Test-Path -LiteralPath (Join-Path $DistDir 'pupue.release.json') -PathType Leaf)) {
        foreach ($relative in @(
            'media\silune-6.gif', 'media\silune-6.mp4', 'media\overview-6.png', 'media\lab-6.png',
            'media\capture-6.png', 'media\settings-6.png',
            'frontend\LICENSES.txt', 'assets\firmware_update\LICENSE.avrdude.txt',
            'assets\firmware_update\THIRD-PARTY-NOTICES.txt'
        )) {
            $dst = Join-Path $stage $relative
            [void][IO.Directory]::CreateDirectory((Split-Path -Parent $dst))
            Copy-Item -LiteralPath (Join-Path $root $relative) -Destination $dst
        }
    }
    foreach ($name in @('app.png', 'app.ico')) {
        $src = Join-Path $root ('assets\' + $name)
        if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $stage ('assets\' + $name)) -Force }
    }
    foreach ($name in @('install.ps1', 'install.cmd', 'install_files.ps1', 'uninstall.ps1', 'uninstall.cmd')) {
        $src = Join-Path $PSScriptRoot $name
        if (Test-Path -LiteralPath $src) {
            New-Item -ItemType Directory -Path (Join-Path $stage 'scripts') -Force | Out-Null
            Copy-Item -LiteralPath $src -Destination (Join-Path $stage ('scripts\' + $name)) -Force
        }
    }

    $payloadWxs = Join-Path $work 'payload.wxs'
    & $heat dir $stage -sw5150 -var var.StageDir -cg PayloadFiles -gg -g1 -sfrag -srd -dr INSTALLFOLDER -out $payloadWxs | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "heat.exe failed with exit code $LASTEXITCODE" }

    $mainWxs = Join-Path $root 'packaging\msi\Pupue.wxs'
    $actions = Join-Path $work 'SiluneActions.dll'
    & rustc --edition 2021 --target x86_64-pc-windows-msvc --crate-type cdylib -C opt-level=s -C panic=abort -C target-feature=+crt-static -o $actions (Join-Path $root 'packaging\msi\actions.rs')
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build the MSI ownership check.' }
    $mainObj = Join-Path $work 'Pupue.wixobj'
    $payloadObj = Join-Path $work 'payload.wixobj'
    & $candle -nologo -arch x64 ('-dVersion=' + $Version) ('-dIconPath=' + (Join-Path $root 'assets\app.ico')) ('-dActionsPath=' + $actions) -out $mainObj $mainWxs | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "candle.exe (main) failed with exit code $LASTEXITCODE" }
    & $candle -nologo -arch x64 ('-dStageDir=' + $stage) -out $payloadObj $payloadWxs | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "candle.exe (payload) failed with exit code $LASTEXITCODE" }
    if (Test-Path -LiteralPath $msi) { Remove-Item -LiteralPath $msi -Force }
    & $light -nologo -ext WixUIExtension -cultures:en-us -sice:ICE91 -sice:ICE64 -sice:ICE38 -sice:ICE61 -out $msi $mainObj $payloadObj | Out-Host
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $msi -PathType Leaf)) { throw "light.exe failed with exit code $LASTEXITCODE" }

    $wixpdb = [IO.Path]::ChangeExtension($msi, '.wixpdb')
    if (Test-Path -LiteralPath $wixpdb) { Remove-Item -LiteralPath $wixpdb -Force -ErrorAction SilentlyContinue }
    & (Join-Path $PSScriptRoot 'write_sha256.ps1') -Path $msi
    if (-not (Test-Path -LiteralPath ($msi + '.sha256') -PathType Leaf)) { throw 'MSI .sha256 was not written.' }
    $size = (Get-Item -LiteralPath $msi).Length
    Write-Host "MSI built: $msi ($size bytes)"
    # Authenticode signing changes the MSI bytes. The release workflow runs
    # scripts\write_sha256.ps1 again after scripts\sign_pe.ps1; do not reuse
    # this sidecar for a signed MSI.
    Write-Host 'Re-run scripts\write_sha256.ps1 after Authenticode signing to refresh .msi.sha256.'
} finally {
    if (Test-Path -LiteralPath $tempRoot) { Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue }
}
