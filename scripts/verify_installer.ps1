#requires -Version 7.0
# Verify the published MSI on a fresh machine, independently of the packaging job.
param([string]$Version, [string]$SourceRef, [hashtable]$Reviewed)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/release_checks.ps1"

if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -cne 'kyomi-ml/Silune') {
    throw 'Only run this installation on a disposable GitHub-hosted Windows runner.'
}
$names = @(Get-SilunePublicNames $Version)
if ($names.Count -ne 1 -or $SourceRef -cne "refs/tags/v$Version" -or $env:ZIP_SHA256 -or
    $env:MSI_SHA256 -notmatch '\A[a-f0-9]{64}\z' -or $env:EXE_SHA256 -notmatch '\A[a-f0-9]{64}\z') {
    throw 'Select the matching tag and supply the reviewed MSI and installed EXE digests.'
}
$msi = $names[0]
$root = Join-Path $env:RUNNER_TEMP 'silune-public'
$records = Join-Path $env:RUNNER_TEMP 'silune-records'
$install = Join-Path $env:RUNNER_TEMP 'silune-public-install'
if (Test-Path -LiteralPath $install) { throw 'Installation directory already exists.' }
$null = New-Item -ItemType Directory -Path $root
$installer = Join-Path $root $msi
$base = Get-SiluneDownloadBase $Version $env:GITHUB_REPOSITORY
Save-SiluneDownload "$base/$msi" $installer $env:MSI_SHA256
Assert-SiluneAttestation $installer
foreach ($name in 'pupue.release.json', 'pupue.sbom.json', "$msi.sha256") {
    $file = Join-Path $root $name
    if ($env:PUBLISHED_TAG) {
        $source = Join-Path $records $name
        Copy-Item -LiteralPath $source -Destination $file
        if ((Get-FileHash -LiteralPath $file).Hash -ne $Reviewed[$name]) { throw "Record changed: $name" }
    } else {
        # A later manual recheck uses the preserved bytes. They must carry
        # provenance from the selected tag, irrespective of changes on master.
        Save-SiluneDownload "https://raw.githubusercontent.com/$env:GITHUB_REPOSITORY/master/docs/releases/v$Version/$name" $file ''
    }
    Assert-SiluneAttestation $file
}
$metadata = Get-Content -LiteralPath (Join-Path $root 'pupue.release.json') -Raw | ConvertFrom-Json -AsHashtable
Assert-SiluneVersionMetadata $metadata $Version
if ($metadata.version -cne $Version -or $metadata.files[$msi] -ne $env:MSI_SHA256 -or
    $metadata.files['Silune.exe'] -ne $env:EXE_SHA256) { throw 'The reviewed digests do not match the final manifest.' }

$msiSignature = Get-AuthenticodeSignature -LiteralPath $installer
$signing = if ($env:PUBLISHED_TAG) { $env:SIGNED } elseif ($msiSignature.Status -eq 'Valid') { '1' } else { '0' }
$required = $env:REQUIRE_AUTHENTICODE -eq 'true'
if ($required -and $signing -cne '1') { throw 'This channel requires Authenticode signing.' }
if (($signing -ceq '1' -and $msiSignature.Status -ne 'Valid') -or
    ($signing -ceq '0' -and $msiSignature.Status -ne 'NotSigned') -or $signing -notin '0','1') {
    throw 'The downloaded MSI differs from the declared signing policy.'
}
$arguments = @('/i', ('"' + $installer + '"'), '/qn', '/norestart', ('INSTALLFOLDER="' + $install + '"'))
$process = Start-Process msiexec.exe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) { throw "Published MSI installation failed ($($process.ExitCode))." }

foreach ($name in 'Silune.exe', 'Silune.exe.sha256', 'pupue.sbom.json') {
    $source = Join-Path $install $name
    $hash = (Get-FileHash -LiteralPath $source).Hash
    if ($metadata.files[$name] -ne $hash -or ($env:PUBLISHED_TAG -and $Reviewed[$name] -ne $hash)) {
        throw "The public installer contains an unexpected $name."
    }
    Assert-SiluneAttestation $source
    if ($name -ne 'pupue.sbom.json') { Copy-Item -LiteralPath $source -Destination $root }
}
$exe = Join-Path $install 'Silune.exe'
$info = (Get-Item -LiteralPath $exe).VersionInfo
if ($info.FileVersion -ne "$(Get-SiluneWindowsVersion $Version).0" -or $info.ProductVersion -ne "$Version.0") { throw 'Installed file version mismatch.' }
$exeSignature = Get-AuthenticodeSignature -LiteralPath $exe
Assert-SiluneSigningPolicy $signing $exeSignature.Status $msiSignature.Status $required
if ($signing -eq '1') { Assert-SilunePublisher $exeSignature $msiSignature }
# Check the signed payload inside the MSI and the signed final release record.
# The workflow subsequently opens the installed editor itself.
$env:PUPUE_DATA_DIR = Join-Path $env:RUNNER_TEMP 'installed-check-profile'
$check = Start-Process $exe -ArgumentList @('--check-update', ('"' + $install + '"')) -WindowStyle Hidden -Wait -PassThru
if ($check.ExitCode -ne 0) { throw 'Installed payload signature check failed.' }
if (Test-SiluneStudioVersion $Version) { & "$PSScriptRoot/test_studio_ui.ps1" -Exe $exe }
"PUBLIC_DIR=$root" >> $env:GITHUB_ENV
"VERIFIED_EXE=$exe" >> $env:GITHUB_ENV
