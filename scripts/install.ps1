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
$manifestFile = Join-Path $sourceDir 'pupue.release.json'
$sourceFull = [IO.Path]::GetFullPath($sourceDir).TrimEnd('\', '/')
if (-not (Test-Path -LiteralPath $shaFile -PathType Leaf)) {
    throw 'pupue.exe.sha256 is missing. The checksum sidecar is required; download the complete release archive or MSI again.'
}
if (-not (Test-Path -LiteralPath $manifestFile -PathType Leaf)) {
    throw 'pupue.release.json is missing. The signed release manifest is required; download the complete release archive or MSI again.'
}
$sidecarText = (Get-Content -LiteralPath $shaFile -Raw).Trim()
if ($sidecarText -notmatch '^([0-9a-fA-F]{64})  pupue\.exe$') { throw "Malformed checksum file: $shaFile" }
$expectedSidecar = $Matches[1].ToLowerInvariant()
$actual = (Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expectedSidecar) { throw 'SHA-256 mismatch for pupue.exe against pupue.exe.sha256. Download it again from the release page.' }
$sidecarHash = (Get-FileHash -LiteralPath $shaFile -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host 'SHA-256 sidecar: OK'

function Get-ReleaseProperty {
    param($Object, [string]$Name)
    if ($null -eq $Object) { return $null }
    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property) { return $null }
    return $property.Value
}

try { $manifest = Get-Content -LiteralPath $manifestFile -Raw | ConvertFrom-Json } catch { throw "pupue.release.json is not valid JSON: $($_.Exception.Message)" }
if ($null -eq $manifest) { throw 'pupue.release.json is empty.' }
$schemaVersion = Get-ReleaseProperty $manifest 'schema_version'
if (($schemaVersion -ne 1) -and ($schemaVersion -ne 2)) { throw "Unsupported release manifest schema_version: $schemaVersion" }
if ([string](Get-ReleaseProperty $manifest 'product') -ne 'Pupue' -or [string](Get-ReleaseProperty $manifest 'platform') -ne 'windows-x64') { throw 'pupue.release.json is not a Pupue windows-x64 release manifest.' }
$manifestVersion = [string](Get-ReleaseProperty $manifest 'version')
if ($manifestVersion -notmatch '^\d+\.\d+\.\d+$') { throw 'pupue.release.json has an invalid version.' }
if ([string](Get-ReleaseProperty $manifest 'variant') -ne 'pupue') { throw 'pupue.release.json describes an unexpected variant.' }
$signature = Get-ReleaseProperty $manifest 'signature'
if ($null -eq $signature -or [string](Get-ReleaseProperty $signature 'scheme') -ne 'ed25519' -or [string](Get-ReleaseProperty $signature 'key_id') -ne 'pupue-release-1' -or [string](Get-ReleaseProperty $signature 'value') -notmatch '^[0-9a-fA-F]{128}$') {
    throw 'pupue.release.json has no well-formed Ed25519 signature for pupue-release-1.'
}
$files = Get-ReleaseProperty $manifest 'files'
if ($null -eq $files) { throw 'pupue.release.json has no files map.' }
$manifestExe = [string](Get-ReleaseProperty $files 'pupue.exe')
if ($manifestExe -notmatch '^[0-9a-f]{64}$') { throw 'pupue.release.json does not list a valid SHA-256 for pupue.exe.' }
if ($manifestExe -ne $actual) { throw 'pupue.exe does not match the hash in pupue.release.json. Download the complete release again.' }
$manifestSidecar = [string](Get-ReleaseProperty $files 'pupue.exe.sha256')
if ($manifestSidecar -notmatch '^[0-9a-f]{64}$') { throw 'pupue.release.json does not list a valid SHA-256 for pupue.exe.sha256.' }
if ($manifestSidecar -ne $sidecarHash) { throw 'pupue.exe.sha256 does not match the hash in pupue.release.json. Download the complete release again.' }
Write-Host "Release manifest: pupue.exe and pupue.exe.sha256 hashes match (schema $schemaVersion, version $manifestVersion)"

# Authenticode is the publisher identity anchor. The executable's own pinned-key
# Ed25519 check below is only an additional check; PowerShell does not implement
# Ed25519 or claim that hash equality proves who built the release.
$authenticode = Get-AuthenticodeSignature -FilePath $sourceExe
if ($authenticode.Status -eq 'Valid') {
    Write-Host "Authenticode: Valid ($($authenticode.SignerCertificate.Subject))"
} elseif ($authenticode.Status -eq 'NotSigned') {
    Write-Warning 'Authenticode: pupue.exe is not signed. Windows cannot verify the publisher; hash and manifest checks are integrity checks only. Trust the source you downloaded from.'
} else {
    throw "Authenticode signature is not valid for pupue.exe: $($authenticode.Status). Refusing to install."
}

$checkOut = Join-Path $env:TEMP ('pupue-install-check-' + [guid]::NewGuid().ToString('N') + '.out')
$checkErr = $checkOut + '.err'
try {
    # Quote the folder: release extracts often live under paths with spaces.
    $checkArgs = '--check-update "' + $sourceFull + '"'
    $check = Start-Process -FilePath $sourceExe -ArgumentList $checkArgs -Wait -PassThru -NoNewWindow -RedirectStandardOutput $checkOut -RedirectStandardError $checkErr
    $checkStdout = if (Test-Path -LiteralPath $checkOut) { Get-Content -LiteralPath $checkOut -Raw } else { '' }
    $checkStderr = if (Test-Path -LiteralPath $checkErr) { Get-Content -LiteralPath $checkErr -Raw } else { '' }
    if ($check.ExitCode -ne 0) { throw "pupue.exe --check-update rejected the release manifest (exit $($check.ExitCode)): $($checkStderr.Trim())" }
    try { $checkInfo = $checkStdout | ConvertFrom-Json } catch { throw "pupue.exe --check-update returned unreadable output: $checkStdout" }
    if ([string]$checkInfo.verified_version -ne $manifestVersion) { throw "pupue.exe --check-update verified version '$($checkInfo.verified_version)', expected '$manifestVersion'." }
    if ([string]$checkInfo.installed -ne $manifestVersion) { throw "The executable reports version '$($checkInfo.installed)' but the manifest is '$manifestVersion'." }
    Write-Host 'Ed25519 manifest: OK via --check-update (additional check; Authenticode is the publisher anchor when signed)'
} finally {
    Remove-Item -LiteralPath $checkOut, $checkErr -Force -ErrorAction SilentlyContinue
}

$installDir = [IO.Path]::GetFullPath($InstallDir)
. (Join-Path $scriptDir 'install_files.ps1')
Assert-PupueDirectory $installDir
$installDir = $installDir.TrimEnd('\', '/')
$destExe = Join-Path $installDir 'pupue.exe'
if (Get-Item -LiteralPath $destExe -Force -ErrorAction SilentlyContinue) {
    $prior = Read-PupueInventory $installDir
    if (-not (Test-PupueRegularFile $destExe) -or
        (Get-FileHash -LiteralPath $destExe -Algorithm SHA256).Hash -ne $prior.Files['pupue.exe']) {
        throw 'Refusing to replace an unknown or modified executable. Choose a new installation directory.'
    }
}
$running = @(Get-CimInstance Win32_Process -Filter "Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $_.ExecutablePath -and $_.ExecutablePath -ieq $destExe
})
if ($running.Count -gt 0) {
    if (-not $Force) {
        throw 'Pupue is running. Close it from the tray menu or pass -Force to stop it.'
    }
    foreach ($proc in $running) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 400
}

Install-PupueFiles -Directory $installDir -Source $sourceDir -Scripts $scriptDir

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
    $version = if ($versionInfo.ProductVersion) { $versionInfo.ProductVersion } else { $manifestVersion }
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
