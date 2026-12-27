[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Silune'),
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
$sourceExe = Join-Path $sourceDir 'Silune.exe'
if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) {
    throw "Silune.exe was not found next to install.ps1. Run install.cmd from an extracted Silune release."
}

$installDir = [IO.Path]::GetFullPath($InstallDir)
. (Join-Path $scriptDir 'install_files.ps1')
Assert-PupueDirectory $installDir
$installDir = $installDir.TrimEnd('\', '/')
Assert-SiluneZipOwner -Directory $installDir -Register:(-not $NoRegistry -or -not $NoStartMenu -or $DesktopShortcut -or $StartWithWindows)

$shaFile = $sourceExe + '.sha256'
$manifestFile = Join-Path $sourceDir 'pupue.release.json'
$sourceFull = [IO.Path]::GetFullPath($sourceDir).TrimEnd('\', '/')
if (-not (Test-Path -LiteralPath $shaFile -PathType Leaf)) {
    throw 'Silune.exe.sha256 is missing. The checksum sidecar is required; download the complete release archive or MSI again.'
}
if (-not (Test-Path -LiteralPath $manifestFile -PathType Leaf)) {
    throw 'pupue.release.json is missing. The signed release manifest is required; download the complete release archive or MSI again.'
}
$sidecarText = (Get-Content -LiteralPath $shaFile -Raw).Trim()
if ($sidecarText -notmatch '^([0-9a-fA-F]{64})  Silune\.exe$') { throw "Malformed checksum file: $shaFile" }
$expectedSidecar = $Matches[1].ToLowerInvariant()
$actual = (Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expectedSidecar) { throw 'SHA-256 mismatch for Silune.exe against Silune.exe.sha256. Download it again from the release page.' }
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
if ([string](Get-ReleaseProperty $manifest 'product') -ne 'Pupue' -or [string](Get-ReleaseProperty $manifest 'platform') -ne 'windows-x64') { throw 'pupue.release.json is not the expected windows-x64 release manifest.' }
$manifestVersion = [string](Get-ReleaseProperty $manifest 'version')
if ($manifestVersion -notmatch '^\d+\.\d+\.\d+$') { throw 'pupue.release.json has an invalid version.' }
if ([string](Get-ReleaseProperty $manifest 'variant') -ne 'pupue') { throw 'pupue.release.json describes an unexpected variant.' }
$signature = Get-ReleaseProperty $manifest 'signature'
if ($null -eq $signature -or [string](Get-ReleaseProperty $signature 'scheme') -ne 'ed25519' -or [string](Get-ReleaseProperty $signature 'key_id') -ne 'pupue-release-1' -or [string](Get-ReleaseProperty $signature 'value') -notmatch '^[0-9a-fA-F]{128}$') {
    throw 'pupue.release.json has no well-formed Ed25519 signature for pupue-release-1.'
}
$files = Get-ReleaseProperty $manifest 'files'
if ($null -eq $files) { throw 'pupue.release.json has no files map.' }
$manifestExe = [string](Get-ReleaseProperty $files 'Silune.exe')
if ($manifestExe -notmatch '^[0-9a-f]{64}$') { throw 'pupue.release.json does not list a valid SHA-256 for Silune.exe.' }
if ($manifestExe -ne $actual) { throw 'Silune.exe does not match the hash in pupue.release.json. Download the complete release again.' }
$manifestSidecar = [string](Get-ReleaseProperty $files 'Silune.exe.sha256')
if ($manifestSidecar -notmatch '^[0-9a-f]{64}$') { throw 'pupue.release.json does not list a valid SHA-256 for Silune.exe.sha256.' }
if ($manifestSidecar -ne $sidecarHash) { throw 'Silune.exe.sha256 does not match the hash in pupue.release.json. Download the complete release again.' }
Write-Host "Release manifest: Silune.exe and Silune.exe.sha256 hashes match (schema $schemaVersion, version $manifestVersion)"

# Authenticode is the publisher identity anchor. The executable's own pinned-key
# Ed25519 check below is only an additional check; PowerShell does not implement
# Ed25519 or claim that hash equality proves who built the release.
$authenticode = Get-AuthenticodeSignature -FilePath $sourceExe
if ($authenticode.Status -eq 'Valid') {
    Write-Host "Authenticode: Valid ($($authenticode.SignerCertificate.Subject))"
} elseif ($authenticode.Status -eq 'NotSigned') {
    Write-Warning 'Authenticode: Silune.exe is not signed. Windows cannot verify the publisher; hash and manifest checks are integrity checks only. Trust the source you downloaded from.'
} else {
    throw "Authenticode signature is not valid for Silune.exe: $($authenticode.Status). Refusing to install."
}

$checkOut = Join-Path $env:TEMP ('silune-install-check-' + [guid]::NewGuid().ToString('N') + '.out')
$checkErr = $checkOut + '.err'
try {
    # Quote the folder: release extracts often live under paths with spaces.
    $checkArgs = '--check-update "' + $sourceFull + '"'
    $check = Start-Process -FilePath $sourceExe -ArgumentList $checkArgs -Wait -PassThru -NoNewWindow -RedirectStandardOutput $checkOut -RedirectStandardError $checkErr
    $checkStdout = if (Test-Path -LiteralPath $checkOut) { Get-Content -LiteralPath $checkOut -Raw } else { '' }
    $checkStderr = if (Test-Path -LiteralPath $checkErr) { Get-Content -LiteralPath $checkErr -Raw } else { '' }
    if ($check.ExitCode -ne 0) { throw "Silune.exe --check-update rejected the release manifest (exit $($check.ExitCode)): $($checkStderr.Trim())" }
    try { $checkInfo = $checkStdout | ConvertFrom-Json } catch { throw "Silune.exe --check-update returned unreadable output: $checkStdout" }
    if ([string]$checkInfo.verified_version -ne $manifestVersion) { throw "Silune.exe --check-update verified version '$($checkInfo.verified_version)', expected '$manifestVersion'." }
    if ([string]$checkInfo.installed -ne $manifestVersion) { throw "The executable reports version '$($checkInfo.installed)' but the manifest is '$manifestVersion'." }
    Write-Host 'Ed25519 manifest: OK via --check-update (additional check; Authenticode is the publisher anchor when signed)'
} finally {
    Remove-Item -LiteralPath $checkOut, $checkErr -Force -ErrorAction SilentlyContinue
}

$destExe = Join-Path $installDir 'Silune.exe'
$knownPath = $null
$oldPath = $null
foreach ($file in @('Silune.exe', 'pupue.exe')) {
    $target = Join-Path $installDir $file
    if (-not (Get-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue)) { continue }
    $prior = Read-PupueInventory $installDir
    if ($prior.Exe -cne $file -or -not (Test-PupueRegularFile $target) -or
        (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -ne $prior.Files[$file]) {
        throw 'Refusing to replace an unknown or modified executable. Choose a new installation directory.'
    }
    $knownPath = $target
    if ($file -ceq 'pupue.exe') { $oldPath = $target }
}
$unkey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Silune'
if (-not $NoRegistry -and (Test-Path -LiteralPath $unkey)) {
    $location = Get-ItemPropertyValue -LiteralPath $unkey -Name InstallLocation -ErrorAction SilentlyContinue
    if ($location -ine $installDir) { throw 'Another Silune installation already owns the uninstall entry.' }
}
$running = @(Get-CimInstance Win32_Process -Filter "Name = 'Silune.exe' OR Name = 'pupue.exe'" -ErrorAction SilentlyContinue | Where-Object {
    $knownPath -and $_.ExecutablePath -and $_.ExecutablePath -ieq $knownPath
})
if ($running.Count -gt 0) {
    if (-not $Force) {
        throw 'Silune is running. Close it from the tray menu or pass -Force to stop it.'
    }
    foreach ($proc in $running) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 400
}

Install-PupueFiles -Directory $installDir -Source $sourceDir -Scripts $scriptDir

if (-not $NoStartMenu) {
    Set-SiluneShortcut ([Environment]::GetFolderPath('Programs')) 'Silune\Silune.lnk' $destExe $oldPath $true
}
if ($DesktopShortcut -or (-not $NoStartMenu -and $oldPath)) {
    Set-SiluneShortcut ([Environment]::GetFolderPath('Desktop')) 'Silune.lnk' $destExe $oldPath ([bool]$DesktopShortcut)
}
if ($StartWithWindows -or (-not $NoRegistry -and $oldPath)) {
    Set-SiluneStartup ([Environment]::GetFolderPath('Startup')) $destExe $oldPath ([bool]$StartWithWindows) ([bool]$NoRegistry)
}

if (-not $NoRegistry) {
    if (-not (Test-Path -LiteralPath $unkey)) { New-Item -Path $unkey | Out-Null }
    $versionInfo = (Get-Item -LiteralPath $destExe).VersionInfo
    $version = if ($versionInfo.ProductVersion) { $versionInfo.ProductVersion } else { $manifestVersion }
    $uninstall = 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $installDir 'uninstall.ps1') + '"'
    $size = [int](((Get-ChildItem -LiteralPath $installDir -File | Measure-Object -Property Length -Sum).Sum) / 1024)
    $values = @{
        DisplayName = 'Silune'
        DisplayVersion = $version
        Publisher = 'Kyomi-ml'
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
    if ($oldPath) {
        $previousKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pupue'
        if ((Get-ItemPropertyValue -LiteralPath $previousKey -Name InstallLocation -ErrorAction SilentlyContinue) -ieq $installDir) {
            Remove-Item -LiteralPath $previousKey -ErrorAction SilentlyContinue
        }
    }
}

Write-Host "Installed Silune to $installDir"
if (-not $NoRegistry) { Write-Host 'Registered in Settings > Apps (current user).' }
if (-not $NoStartMenu -and -not $NoRegistry) { Write-Host 'Start Menu shortcut: Silune' }

if (-not $NoLaunch) {
    Start-Process -FilePath $destExe -WorkingDirectory $installDir
    Write-Host 'Silune launched.'
}
