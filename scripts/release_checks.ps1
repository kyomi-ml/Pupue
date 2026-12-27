#requires -Version 7.0
# Pure checks shared by the publication job, public download job and offline tests.

function Assert-SiluneDistributionReview([string[]]$Lines) {
    $status = @($Lines | Where-Object { $_ -match '^\s*Review status:' })
    if ($status.Count -ne 1 -or $status[0] -cne 'Review status: approved') {
        throw 'Public distribution review remains open. See docs/engineering/DISTRIBUTION-REVIEW.md. Unsigned QA is available separately.'
    }
}

function Assert-SiluneSigningPolicy {
    param([string]$Expected, [string]$ExeStatus, [string]$MsiStatus, [bool]$Required)
    if ($Required -and $Expected -cne '1') { throw 'This channel requires Authenticode signing.' }
    $status = switch -CaseSensitive ($Expected) {
        '1' { 'Valid' }
        '0' { 'NotSigned' }
        default { throw 'Missing or invalid signing decision.' }
    }
    if ($ExeStatus -cne $status -or $MsiStatus -cne $status) {
        throw "Expected $status on both Windows packages. EXE=$ExeStatus MSI=$MsiStatus."
    }
}

function Get-SiluneReleaseNames([string]$Version) {
    if ($Version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Invalid release version.' }
    $package = "Silune-$Version-windows-x64"
    @('Silune.exe', 'Silune.exe.sha256', 'pupue.release.json', 'pupue.sbom.json',
      "$package.msi", "$package.msi.sha256", "$package.zip", "$package.zip.sha256", 'silune-6.mp4')
}

function Assert-SiluneReleaseHashes([string]$Version, [hashtable]$Hashes) {
    $required = @(Get-SiluneReleaseNames $Version)
    if ($Hashes.Count -ne $required.Count) { throw 'Expected exactly nine files from the publishing job.' }
    foreach ($name in $required) {
        if ($Hashes.Keys -cnotcontains $name -or $Hashes[$name] -notmatch '\A[a-f0-9]{64}\z') {
            throw "Missing or invalid digest for $name."
        }
    }
}

function Get-SiluneReleaseHashes([string]$Version) {
    $files = @{}
    foreach ($name in Get-SiluneReleaseNames $Version) {
        $base = if ($name -eq 'silune-6.mp4') { 'media' } else { 'dist' }
        $files[$name] = (Get-FileHash -LiteralPath (Join-Path $base $name) -Algorithm SHA256 -ErrorAction Stop).Hash
    }
    Assert-SiluneReleaseHashes $Version $files
    return $files
}
