[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Pupue'),
    [string]$SourceDir,
    [switch]$StartWithWindows,
    [switch]$DesktopShortcut,
    [switch]$NoStartMenu,
    [switch]$NoLaunch,
    [switch]$NoRegistry,
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($SourceDir) { $sourceDir = [IO.Path]::GetFullPath($SourceDir) } else { $sourceDir = $scriptDir }
$sourceExe = Join-Path $sourceDir 'pupue.exe'
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) {
    throw "pupue.exe was not found next to install.ps1. Run install.cmd from an extracted Pupue release."
}

$shaFile = $sourceExe + '.sha256'
if (Test-Path -LiteralPath $shaFile -PathType Leaf) {
    $parts = ((Get-Content -LiteralPath $shaFile -Raw).Trim() -split '\s+')
    $expected = $parts[0].ToLowerInvariant()
    if ($expected.Length -ne 64) { throw "Malformed checksum file: $shaFile" }
    $actual = (Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) { throw "SHA-256 mismatch for pupue.exe. Download it again from the release page." }
    Write-Host 'SHA-256: OK'
} else {
    Write-Warning 'pupue.exe.sha256 is missing; skipping checksum verification.'
}

$installDir = [IO.Path]::GetFullPath($InstallDir)
$destExe = Join-Path $installDir 'pupue.exe'
$sourceFull = [IO.Path]::GetFullPath($sourceDir)

$running = @(Get-CimInstance Win32_Process -Filter "Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -and ($_.ExecutablePath -ieq $destExe -or $_.ExecutablePath -ieq $sourceExe)
})
if ($running.Count -gt 0) {
    if (-not $Force) {
        throw 'Pupue is running. Close it from the tray menu or pass -Force to stop it.'
    }
    foreach ($proc in $running) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 400
}

New-Item -ItemType Directory -Path $installDir -Force | Out-Null

$payload = @(
    'pupue.exe', 'pupue.exe.sha256', 'pupue.release.json', 'pupue.sbom.json',
    'LICENSE', 'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md',
    'PRIVACY.md', 'SUPPORT.md', 'CONTRIBUTING.md', 'PERFORMANCE.md',
    'THIRD_PARTY_NOTICES.md'
)
foreach ($name in $payload) {
    $src = Join-Path $sourceDir $name
    if (-not (Test-Path -LiteralPath $src -PathType Leaf)) {
        continue
    }
    $dst = Join-Path $installDir $name
    if ($src -ine $dst) { Copy-Item -LiteralPath $src -Destination $dst -Force }
    try { Unblock-File -LiteralPath $dst -ErrorAction SilentlyContinue } catch { }
}
foreach ($name in @('uninstall.ps1', 'uninstall.cmd')) {
    $src = Join-Path $scriptDir $name
    if (-not (Test-Path -LiteralPath $src -PathType Leaf)) { throw "Missing $name next to install.ps1" }
    $dst = Join-Path $installDir $name
    if ($src -ine $dst) { Copy-Item -LiteralPath $src -Destination $dst -Force }
    try { Unblock-File -LiteralPath $dst -ErrorAction SilentlyContinue } catch { }
}

function New-PupueShortcut {
    param([string]$LinkPath, [string]$TargetPath, [string]$Arguments = '')
    $parent = Split-Path -Parent $LinkPath
    if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($LinkPath)
    $link.TargetPath = $TargetPath
    $link.Arguments = $Arguments
    $link.WorkingDirectory = Split-Path -Parent $TargetPath
    $link.Description = 'Pupue - SteelSeries trigger controller'
    $link.IconLocation = "$TargetPath,0"
    $link.Save()
}

if (-not $NoStartMenu) {
    $programs = [Environment]::GetFolderPath('Programs')
    New-PupueShortcut (Join-Path $programs 'Pupue.lnk') $destExe
}
if ($DesktopShortcut) {
    New-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Pupue.lnk') $destExe
}
if ($StartWithWindows) {
    New-PupueShortcut (Join-Path ([Environment]::GetFolderPath('Startup')) 'Pupue.lnk') $destExe
}

if (-not $NoRegistry) {
    $unkey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pupue'
    New-Item -Path $unkey -Force | Out-Null
    $versionInfo = (Get-Item -LiteralPath $destExe).VersionInfo
    $version = if ($versionInfo.ProductVersion) { $versionInfo.ProductVersion } else { '4.0.0' }
    $uninstall = 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $installDir 'uninstall.ps1') + '"'
    $size = [int](((Get-ChildItem -LiteralPath $installDir -File | Measure-Object -Property Length -Sum).Sum) / 1024)
    $values = @{
        DisplayName = 'Pupue'
        DisplayVersion = $version
        Publisher = 'DR1XX'
        InstallLocation = $installDir
        DisplayIcon = "$destExe,0"
        UninstallString = $uninstall
        QuietUninstallString = "$uninstall -Quiet"
        NoModify = 1
        NoRepair = 1
        EstimatedSize = $size
        InstallDate = (Get-Date -Format 'yyyyMMdd')
    }
    foreach ($key in $values.Keys) { Set-ItemProperty -Path $unkey -Name $key -Value $values[$key] }
}

Write-Host "Installed Pupue to $installDir"
if (-not $NoRegistry) { Write-Host 'Registered in Settings > Apps (current user).' }
if (-not $NoStartMenu -and -not $NoRegistry) { Write-Host 'Start Menu shortcut: Pupue' }
if ($StartWithWindows) { Write-Host 'Pupue will start with Windows (Startup folder shortcut).' }

if (-not $NoLaunch) {
    Start-Process -FilePath $destExe -WorkingDirectory $installDir
    Write-Host 'Pupue started in the notification area.'
}
