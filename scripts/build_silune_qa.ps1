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
$version = '6.0.0'
$baseName = "Silune-$version-windows-x64"
$folderName = "Silune-$version-QA"
$dist = Join-Path $root 'dist'
$final = Join-Path $dist $folderName
$sourceExe = (Resolve-Path -LiteralPath $Exe -ErrorAction Stop).ProviderPath
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) { throw "Missing application: $sourceExe" }
if ((Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw) -notmatch '(?m)^version\s*=\s*"([^"]+)"' -or
    $Matches[1] -ne $version) { throw "Expected Cargo.toml package version $version." }
if ((Test-Path -LiteralPath $dist) -and
    ((Get-Item -LiteralPath $dist -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The dist folder must be a regular directory.'
}
if (Test-Path -LiteralPath $final) { throw "Preserving the existing QA directory: $final. Archive it before rebuilding." }
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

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
    if ($info.FileVersion -notin @($version, "$version.0") -or
        $info.ProductVersion -notin @($version, "$version.0")) {
        throw "The Windows file and product versions must both report $version."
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

# Read MSI tables without executing the installer or any custom actions.
function Assert-SiluneQaMsi([string]$File, [hashtable]$Sizes) {
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $database = $installer.OpenDatabase($File, 0)
    try {
        $view = $database.OpenView("SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = 'ProductVersion'")
        $view.Execute()
        $row = $view.Fetch()
        if (-not $row -or $row.StringData(1) -ne $version) { throw 'Incorrect MSI product version.' }
        $view.Close()
        $view = $database.OpenView('SELECT `FileName`, `FileSize` FROM `File`')
        $view.Execute()
        $seen = @{}
        while ($null -ne ($row = $view.Fetch())) {
            $name = ($row.StringData(1) -split '\|')[-1]
            if ($seen.ContainsKey($name) -or -not $Sizes.ContainsKey($name) -or
                $Sizes[$name] -ne $row.IntegerData(2)) { throw "Unexpected MSI payload: $name" }
            $seen[$name] = $true
        }
        $view.Close()
        if ($seen.Count -ne $Sizes.Count) { throw "MSI payload is incomplete ($($seen.Count) of $($Sizes.Count))." }
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($database)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
    }
}

# Write only the named files. Never enumerate a release folder, the current
# user's data directory, or arbitrary new files added under docs or assets.
function Write-SiluneQaZip([string]$Path, [hashtable]$Files) {
    $expected = @{}
    $zip = [IO.Compression.ZipFile]::Open($Path, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in ($Files.Keys | Sort-Object)) {
            if ($name -notmatch '^(LICENSE|Silune\.exe(\.sha256)?|[a-zA-Z0-9._/-]+\.(md|txt|svg|png))$' -or
                $name.StartsWith('/') -or $name.Contains('..')) { throw "Unsafe QA archive entry: $name" }
            $expected[$name] = Get-SiluneQaHash $Files[$name]
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $Files[$name], $name, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $zip.Dispose() }

    $zip = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName
            if (-not $expected.ContainsKey($name)) { throw "Unexpected ZIP entry: $name" }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne $expected[$name]) { throw "ZIP content mismatch: $name" }
            $expected.Remove($name)
        }
        if ($expected.Count) { throw "Missing ZIP entries: $($expected.Keys -join ', ')" }
    } finally { $zip.Dispose() }
}

$uid = [guid]::NewGuid().ToString('N')
$scratch = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "silune-qa-$uid")).FullName
$isolated = (New-Item -ItemType Directory -Path (Join-Path $scratch 'version')).FullName
$payload = (New-Item -ItemType Directory -Path (Join-Path $scratch 'payload')).FullName
$sourceHash = Get-SiluneQaHash $sourceExe
$binary = Join-Path $payload 'Silune.exe'
Copy-SiluneQaFile $sourceExe $binary
Assert-SiluneQaExecutable $binary $isolated
if ((Get-SiluneQaHash $binary) -ne $sourceHash) { throw 'The release executable changed while packaging.' }

# The stock builder recursively gathers docs, screenshots and install scripts.
# A fresh input tree lets us use it verbatim while excluding movies, other
# executables, private settings and installer helpers from both packages.
$tree = Join-Path $scratch 'source'
foreach ($file in @('scripts/build_msi.ps1', 'scripts/write_sha256.ps1', 'packaging/msi/Pupue.wxs')) {
    Copy-SiluneQaFile (Join-Path $root $file) (Join-Path $tree $file)
}
$names = @(
    'LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md',
    'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md', 'PRIVACY.md', 'SUPPORT.md',
    'CONTRIBUTING.md', 'PERFORMANCE.md', 'THIRD_PARTY_NOTICES.md',
    'docs/GUIDE.ru.md', 'docs/CLI.ru.md', 'docs/CLI.en.md', 'docs/DEVICES.md', 'docs/SILUNE-6.md',
    'docs/ULX.md', 'docs/ZOWIE.md', 'docs/DESKTOP.md', 'docs/LAB.md',
    'docs/engineering/ARCHITECTURE.md', 'docs/engineering/QA-5.0.0.md',
    'assets/app.png', 'assets/branding/silune.svg',
    'assets/screenshots/board-status.png', 'assets/screenshots/capture.png', 'assets/screenshots/overview.png'
)
$archive = @{}
$msiSizes = @{}
foreach ($name in ($names + @('assets/app.ico'))) {
    $path = Join-Path $tree $name
    Copy-SiluneQaFile (Join-Path $root $name) $path
    $msiSizes[[IO.Path]::GetFileName($name)] = ([IO.FileInfo]$path).Length
    if ($name -ne 'assets/app.ico') { $archive[$name] = $path }
}
foreach ($name in @('frontend/LICENSES.txt', 'assets/firmware_update/LICENSE.avrdude.txt',
                    'assets/firmware_update/THIRD-PARTY-NOTICES.txt')) {
    $leaf = [IO.Path]::GetFileName($name)
    $path = Join-Path $tree "docs/licenses/$leaf"
    Copy-SiluneQaFile (Join-Path $root $name) $path
    $msiSizes[$leaf] = ([IO.FileInfo]$path).Length
    $archive[$name] = $path
}
if (Test-Path -LiteralPath (Join-Path $root 'media/overview-6.png') -PathType Leaf) {
    $archive['media/overview-6.png'] = Join-Path $root 'media/overview-6.png'
}
& (Join-Path $tree 'scripts/write_sha256.ps1') -Path $binary
foreach ($name in @('Silune.exe', 'Silune.exe.sha256')) {
    $path = Join-Path $payload $name
    $msiSizes[$name] = ([IO.FileInfo]$path).Length
    $archive[$name] = $path
}
& (Join-Path $tree 'scripts/build_msi.ps1') -DistDir $payload -Version $version -WixDir $WixDir
$msi = Join-Path $payload "Silune-$version-windows-x64.msi"
if ((Get-Content -LiteralPath "$msi.sha256" -Raw).Trim() -ne
    ((Get-SiluneQaHash $msi) + '  ' + [IO.Path]::GetFileName($msi))) { throw 'MSI checksum mismatch.' }
Assert-SiluneQaMsi $msi $msiSizes

# Place a completed package in dist only after all checks succeed. A failed
# attempt never replaces an earlier QA build. Retain the work tree for review.
[void][IO.Directory]::CreateDirectory($dist)
$stage = (New-Item -ItemType Directory -Path (Join-Path $dist ".$folderName-$uid")).FullName
Write-SiluneQaZip (Join-Path $stage "$baseName.zip") $archive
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
Write-Host "Local unsigned QA build: $final"
Write-Host "Retained isolated packaging inputs: $scratch"
