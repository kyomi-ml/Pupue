[CmdletBinding()]
param(
    [string]$OutputDir
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $OutputDir) { $OutputDir = Join-Path $root 'dist' }
$dist = Join-Path $root 'dist'
$exe = Join-Path $dist 'Silune.exe'
$manifestPath = Join-Path $dist 'pupue.release.json'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Build and package first: $exe is missing." }
if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw "Release manifest missing: $manifestPath" }

$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
$version = [string]$manifest.version
if ($version -notmatch '\A\d+\.\d+\.\d+\z') { throw 'Invalid release manifest version.' }

function Remove-SiluneZipWorkspace {
    param([string]$Path)
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if (-not $item) { return }
    $temp = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
    if (-not $item.PSIsContainer -or $item.Parent.FullName.TrimEnd('\') -ine $temp -or
        $item.Name -cnotmatch '^silune-portable-(check-)?[a-f0-9]{32}$' -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected portable staging directory.'
    }
    Remove-Item -LiteralPath $item.FullName -Recurse -Force
}

$stage = Join-Path $env:TEMP ('silune-portable-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage -Force | Out-Null
try {
    $fromDist = @('Silune.exe', 'Silune.exe.sha256', 'pupue.release.json', 'pupue.sbom.json')
    $fromRoot = @('LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md', 'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md', 'PRIVACY.md', 'SUPPORT.md', 'CONTRIBUTING.md', 'PERFORMANCE.md', 'THIRD_PARTY_NOTICES.md')
    foreach ($name in ($fromDist + $fromRoot)) {
        $src = if ($fromDist -contains $name) { Join-Path $dist $name } else { Join-Path $root $name }
        if (-not (Test-Path -LiteralPath $src -PathType Leaf)) { throw "Portable payload missing: $src" }
        Copy-Item -LiteralPath $src -Destination (Join-Path $stage $name) -Force
    }
    $installScripts = @('install.ps1', 'install_files.ps1', 'uninstall.ps1', 'install.cmd', 'uninstall.cmd')
    foreach ($name in $installScripts) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination (Join-Path $stage $name) -Force
    }

    # Keep README links working inside the extracted archive: include docs,
    # illustrations and a scripts/ mirror of the installers (the root copies
    # stay for the documented 'run install.cmd' flow).
    $docsDir = Join-Path $root 'docs'
    if (Test-Path -LiteralPath $docsDir) { Copy-Item -LiteralPath $docsDir -Destination (Join-Path $stage 'docs') -Recurse -Force }
    New-Item -ItemType Directory -Path (Join-Path $stage 'assets\branding'), (Join-Path $stage 'assets\screenshots'), (Join-Path $stage 'scripts') -Force | Out-Null
    foreach ($name in @('app.png', 'app.ico')) { Copy-Item -LiteralPath (Join-Path $root ('assets\' + $name)) -Destination (Join-Path $stage ('assets\' + $name)) -Force }
    foreach ($sub in @('branding', 'screenshots')) {
        # The older guide still links to PNGs. Its GIF and film are archived.
        Get-ChildItem -LiteralPath (Join-Path $root ('assets\' + $sub)) -File |
            Where-Object { $sub -ne 'screenshots' -or $_.Extension -eq '.png' } |
            ForEach-Object {
                Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $stage ('assets\' + $sub + '\' + $_.Name)) -Force
            }
    }
    $supplement = @(
        'media\silune-6.gif', 'media\silune-6.mp4', 'media\overview-6.png', 'media\lab-6.png',
        'media\capture-6.png', 'media\settings-6.png',
        'frontend\LICENSES.txt', 'assets\firmware_update\LICENSE.avrdude.txt',
        'assets\firmware_update\THIRD-PARTY-NOTICES.txt'
    )
    foreach ($relative in $supplement) {
        $dst = Join-Path $stage $relative
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $dst))
        Copy-Item -LiteralPath (Join-Path $root $relative) -Destination $dst
    }
    foreach ($name in $installScripts) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination (Join-Path $stage ('scripts\' + $name)) -Force
    }

    if (-not (Test-Path -LiteralPath $OutputDir)) { New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null }
    $zip = Join-Path ([IO.Path]::GetFullPath($OutputDir)) ("Silune-$version-windows-x64.zip")
    if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal

    & (Join-Path $PSScriptRoot 'write_sha256.ps1') -Path $zip
    if (-not (Test-Path -LiteralPath ($zip + '.sha256') -PathType Leaf)) { throw 'Portable archive .sha256 was not written.' }

    # Verify extraction, the required payload and that the archive carries the exact release exe.
    $check = Join-Path $env:TEMP ('silune-portable-check-' + [guid]::NewGuid().ToString('N'))
    try {
        Expand-Archive -LiteralPath $zip -DestinationPath $check -Force
        foreach ($name in ($fromDist + $fromRoot + $installScripts + $supplement)) {
            if (-not (Test-Path -LiteralPath (Join-Path $check $name) -PathType Leaf)) { throw "Portable archive is missing $name" }
        }
        $insideHash = (Get-FileHash -LiteralPath (Join-Path $check 'Silune.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
        $exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($insideHash -ne $exeHash) { throw 'Portable archive exe hash mismatch.' }
        # Exercise the actual allowlist and inventory without shell integration.
        & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $check
        & {
            . (Join-Path $PSScriptRoot 'install_files.ps1')
            $installed = Join-Path $check 'isolated-install'
            Install-PupueFiles -Directory $installed -Source $check -Scripts $check
            & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $installed
            Remove-PupueFiles -Directory $installed
            if ([IO.Directory]::Exists($installed)) { throw 'ZIP install left files after removal.' }
        }
    } finally {
        Remove-SiluneZipWorkspace $check
    }
    Write-Host "Portable archive: $zip"
    Write-Host "SHA-256: $((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant())"
} finally {
    Remove-SiluneZipWorkspace $stage
}
