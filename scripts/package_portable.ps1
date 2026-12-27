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

. (Join-Path $PSScriptRoot 'package_checks.ps1')
$files = Get-SilunePackageFiles -Root $root -Dist $dist -Zip
$stage = Join-Path $env:TEMP ('silune-portable-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    $name = "Silune-$version-windows-x64.zip"
    $zip = Join-Path $stage $name
    Write-SilunePackageZip $zip $files
    # Verify extraction, the required payload and that the archive carries the exact release exe.
    $check = Join-Path $env:TEMP ('silune-portable-check-' + [guid]::NewGuid().ToString('N'))
    try {
        Expand-Archive -LiteralPath $zip -DestinationPath $check -Force
        # Exercise the actual allowlist and inventory without shell integration.
        & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $check
        & {
            $installed = Join-Path $check 'isolated-install'
            Install-PupueFiles -Directory $installed -Source $check -Scripts $check
            & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $installed
            Remove-PupueFiles -Directory $installed
            if ([IO.Directory]::Exists($installed)) { throw 'ZIP install left files after removal.' }
        }
    } finally {
        Remove-SiluneZipWorkspace $check
    }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetFullPath($OutputDir))
    $target = Join-Path ([IO.Path]::GetFullPath($OutputDir)) $name
    Copy-Item -LiteralPath $zip -Destination $target -Force
    if ((Get-FileHash -LiteralPath $target).Hash -ne (Get-FileHash -LiteralPath $zip).Hash) { throw 'Portable copy failed.' }
    & (Join-Path $PSScriptRoot 'write_sha256.ps1') -Path $target
    Write-Host "Portable archive: $target"
    Write-Host "SHA-256: $((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant())"
} finally {
    Remove-SiluneZipWorkspace $stage
}
