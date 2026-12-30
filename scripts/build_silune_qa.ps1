# Windows-only. Build local unsigned QA artifacts from a trusted release executable.
# No install, publication, profile migration, signing key or release manifest.
# Example: .\scripts\build_silune_qa.ps1 -Exe .\target\release\pupue.exe
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$WixDir = (Join-Path $env:TEMP 'pupue-wix314')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if ((Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw) -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$version = $Matches[1]
. (Join-Path $PSScriptRoot 'windows_version.ps1')
$windowsVersion = Get-SiluneWindowsVersion $version
$baseName = "Silune-$version-QA-windows-x64"
$folderName = "Silune-$version-QA"
$dist = Join-Path $root 'dist'
$final = Join-Path $dist $folderName
$sourceExe = (Resolve-Path -LiteralPath $Exe -ErrorAction Stop).ProviderPath
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) { throw "Missing application: $sourceExe" }
if ((Test-Path -LiteralPath $dist) -and
    ((Get-Item -LiteralPath $dist -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The dist folder must be a regular directory.'
}
if (Test-Path -LiteralPath $final) { throw "Preserving the existing QA directory: $final. Archive it before rebuilding." }
. (Join-Path $PSScriptRoot 'package_checks.ps1')

function Get-SiluneQaHash([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Copy-SiluneQaFile([string]$Source, [string]$Target) {
    $file = Get-Item -LiteralPath $Source -Force
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular file: $Source"
    }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Target))
    [IO.File]::Copy($file.FullName, $Target, $false)
}

function Assert-SiluneQaExecutable([string]$File, [string]$IsolatedDir) {
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($File)
    if ($info.FileVersion -notin @($windowsVersion, "$windowsVersion.0") -or
        $info.ProductVersion -notin @($version, "$version.0")) {
        throw "Expected file version $windowsVersion and product version $version."
    }
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($File))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw 'Expected a Windows executable.' }
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'The QA build must contain an x64 PE executable.'
        }
    } finally { $reader.Dispose() }

    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $File
    $start.Arguments = '--version'
    $start.WorkingDirectory = $IsolatedDir
    $start.CreateNoWindow = $true
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    foreach ($key in @('LOCALAPPDATA', 'APPDATA', 'PUPUE_APP_DIR', 'PUPUE_DATA_DIR', 'PUPUE_BUNDLE_DIR')) {
        $start.EnvironmentVariables[$key] = $IsolatedDir
    }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        if (-not $process.WaitForExit(15000)) {
            $process.Kill()
            throw 'The --version check timed out.'
        }
        if ($process.ExitCode -ne 0 -or $output.Result.Trim() -ne "Silune $version") {
            throw "Expected Silune.exe --version to report Silune $version."
        }
    } finally { $process.Dispose() }
}

$uid = [guid]::NewGuid().ToString('N')
$scratch = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "silune-qa-$uid")).FullName
$isolated = (New-Item -ItemType Directory -Path (Join-Path $scratch 'version')).FullName
$payload = (New-Item -ItemType Directory -Path (Join-Path $scratch 'payload')).FullName
$sourceHash = Get-SiluneQaHash $sourceExe
$binary = Join-Path $payload 'Silune.exe'
Copy-SiluneQaFile $sourceExe $binary
Assert-SiluneQaExecutable $binary $isolated
& node (Join-Path $PSScriptRoot 'check_distribution.mjs') $binary
if ($LASTEXITCODE -ne 0) { throw 'QA executable is missing required resources.' }
if ((Get-SiluneQaHash $binary) -ne $sourceHash) { throw 'The release executable changed while packaging.' }

& (Join-Path $PSScriptRoot 'write_sha256.ps1') -Path $binary
$archive = Get-SilunePackageFiles -Root $root -Dist $payload -QA -Zip
& (Join-Path $PSScriptRoot 'build_msi.ps1') -DistDir $payload -Version $version -WixDir $WixDir -QA
$msi = Join-Path $payload "$baseName.msi"
if ((Get-Content -LiteralPath "$msi.sha256" -Raw).Trim() -ne
    ((Get-SiluneQaHash $msi) + '  ' + [IO.Path]::GetFileName($msi))) { throw 'MSI checksum mismatch.' }

# Place a completed package in dist only after all checks succeed. A failed
# attempt never replaces an earlier QA build. Retain the work tree for review.
[void][IO.Directory]::CreateDirectory($dist)
$stage = (New-Item -ItemType Directory -Path (Join-Path $dist ".$folderName-$uid")).FullName
$zipPath = Join-Path $stage "$baseName.zip"
Write-SilunePackageZip $zipPath $archive
$extracted = Join-Path $scratch 'zip-check'
[IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $extracted)
& (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $extracted
Copy-SiluneQaFile $binary (Join-Path $stage 'Silune.exe')
Copy-SiluneQaFile $msi (Join-Path $stage "$baseName.msi")
if ((Get-SiluneQaHash (Join-Path $stage 'Silune.exe')) -ne $sourceHash -or
    (Get-SiluneQaHash (Join-Path $stage "$baseName.msi")) -ne (Get-SiluneQaHash $msi)) {
    throw 'A final artifact differs from its verified input.'
}
$lines = foreach ($name in @('Silune.exe', "$baseName.msi", "$baseName.zip")) {
    (Get-SiluneQaHash (Join-Path $stage $name)) + '  ' + $name
}
$sums = Join-Path $stage 'SHA256SUMS.txt'
Set-Content -LiteralPath $sums -Value $lines -Encoding ASCII
foreach ($line in (Get-Content -LiteralPath $sums)) {
    $hash, $name = $line -split '  ', 2
    if ($hash -ne (Get-SiluneQaHash (Join-Path $stage $name))) { throw "Checksum mismatch: $name" }
}
if ([IO.Path]::GetDirectoryName($stage) -ne $dist -or [IO.Path]::GetDirectoryName($final) -ne $dist -or
    [IO.Path]::GetFileName($stage) -ne ".$folderName-$uid" -or (Test-Path -LiteralPath $final)) {
    throw 'Unexpected or occupied QA destination.'
}
[IO.Directory]::Move($stage, $final)
Write-Warning 'The QA MSI replaces the installed version. Use the EXE with an isolated profile for a demo.'
Write-Host "Local unsigned QA build: $final"
Write-Host "Retained isolated packaging inputs: $scratch"
