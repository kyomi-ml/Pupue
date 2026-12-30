#requires -Version 7.0
# Pure checks shared by the publication job, public download job and offline tests.
. (Join-Path $PSScriptRoot 'windows_version.ps1')

function Assert-SiluneDistributionReview([string[]]$Lines) {
    $status = @($Lines | Where-Object { $_ -match '^\s*Review status:' })
    if ($status.Count -ne 1 -or $status[0] -cne 'Review status: approved') {
        throw 'Public distribution review remains open for this channel. Unsigned QA is available separately.'
    }
}

function Get-SiluneDistribution([string]$Root) {
    $mode = (Get-Content -LiteralPath (Join-Path $Root 'packaging/distribution.txt') -Raw -ErrorAction Stop).Trim()
    if ($mode -cnotin 'desktop-only', 'bundled') { throw 'Unknown distribution channel.' }
    return $mode
}

function Assert-SiluneChannelReview([string]$Root) {
    $mode = Get-SiluneDistribution $Root
    $record = if ($mode -ceq 'desktop-only') { 'DESKTOP-DISTRIBUTION-REVIEW.md' } else { 'DISTRIBUTION-REVIEW.md' }
    $review = Get-Content -LiteralPath (Join-Path $Root "docs/engineering/$record") -ErrorAction Stop
    Assert-SiluneDistributionReview $review
    if ($mode -ceq 'desktop-only') {
        $cargo = Get-Content -LiteralPath (Join-Path $Root 'Cargo.toml') -Raw -ErrorAction Stop
        if ($cargo -cnotmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
        $version = $Matches[1]
        $records = @($review | Where-Object { $_ -match '^Reviewed product:' })
        if ($records.Count -ne 1 -or $records[0] -cne "Reviewed product: $version") {
            throw 'Recheck the desktop payload and its notices for this version.'
        }
    }
    return $mode
}

function Assert-SiluneReleaseNotes([string]$Version, [string]$Text) {
    $assets = @(Get-SilunePublicNames $Version)
    $heading = '^#{1,2}\s+Silune\s+v?' + [regex]::Escape($Version) + '(?=\s|$)'
    $preview = $Version.StartsWith('0.')
    if ($Text.TrimStart() -cnotmatch $heading -or
        $Text -match '(?i)\b(?:candidate|beta|pre-?release|rc[ .-]*\d*|qa|кандидат\w*|бета|предрелиз\w*)\b' -or
        (($Text -match '(?i)\bpreview\b') -ne $preview)) {
        throw 'Release notes must start with the correct version and label only 0.x releases as Preview.'
    }
    $base = "https://github.com/kyomi-ml/Silune/releases/download/v$Version"
    foreach ($name in $assets | Where-Object { $_ -match '\.(msi|zip|exe)$' }) {
        if ($Text -cnotmatch ([regex]::Escape("$base/$name") + '(?=[\s)>]|$)')) { throw "Missing versioned download for $name." }
    }
    foreach ($link in [regex]::Matches($Text, 'https?://[^\s)<>"\]]+')) {
        $url = $link.Value
        if ($url -match '/releases/(?:download/|latest\b|tag/)' -or $url -match '\.(msi|zip|exe)(?:[?#]|$)') {
            $leaf = $url.Split('/')[-1]
            if ($url -cne "https://github.com/kyomi-ml/Silune/releases/tag/v$Version" -and
                ($url -cne "$base/$leaf" -or $leaf -cnotin $assets)) { throw 'Stale or unknown release link in the release notes.' }
        }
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

function Assert-SilunePublisher($Exe, $Msi) {
    if (!$Exe.TimeStamperCertificate -or !$Msi.TimeStamperCertificate -or !$Exe.SignerCertificate.Thumbprint -or
        $Exe.SignerCertificate.Thumbprint -ne $Msi.SignerCertificate.Thumbprint) {
        throw 'Both packages require a trusted timestamp and the same Authenticode publisher.'
    }
}

# Archive aliases affect GitHub downloads only. Filenames, signed records,
# MSI versions and original attestation refs still identify the binary build.
function Get-SiluneDownloadBase([string]$Version, [string]$Repository = 'kyomi-ml/Silune') {
    if ($Version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Invalid download version.' }
    $tag = switch ($Version) {
        '4.0.0' { 'v0.4.0' }
        '5.0.0' { 'v0.5.0' }
        '6.0.0' { 'v0.6.0' }
        '7.0.0' { 'v0.7.0' }
        '7.0.1' { 'v0.7.1' }
        '7.0.2' { 'v0.7.2' }
        '7.1.0' { 'v0.7.3' }
        default { "v$Version" }
    }
    return "https://github.com/$Repository/releases/download/$tag"
}

function Save-SiluneDownload {
    param([string]$Url, [string]$Path, [string]$Hash, [hashtable]$Headers = @{})
    # Retry a lost TLS connection as well as a temporary HTTP failure. Redact
    # the redirected URL on failure, since it can contain a signed query.
    $part = $Path + '.partial'
    if ([IO.File]::Exists($Path) -or [IO.File]::Exists($part)) { throw 'Download destination is occupied.' }
    try {
        foreach ($attempt in 1..5) {
            try {
                if ($attempt -eq 3 -and !$Headers.Count -and (Get-Command curl.exe -ErrorAction SilentlyContinue)) {
                    # Use a fresh Windows HTTPS client for a flaky public CDN.
                    # A draft's Authorization header must never enter process arguments.
                    & curl.exe --fail --silent --location --proto '=https' --proto-redir '=https' --connect-timeout 15 --max-time 120 --retry 4 --retry-all-errors --retry-delay 2 --retry-max-time 60 --output $part $Url
                    if ($LASTEXITCODE) { throw 'Public HTTPS transfer failed.' }
                } else {
                    Invoke-WebRequest -Uri $Url -Headers $Headers -OutFile $part -TimeoutSec 120 -ErrorAction Stop
                }
                break
            } catch {
                if ($attempt -eq 5) { throw "Cannot download $([IO.Path]::GetFileName($Path)) after five attempts." }
                Start-Sleep -Milliseconds (800 * $attempt + (Get-Random -Maximum 400))
            }
        }
        if ($Hash -and (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash -ne $Hash) {
            throw "Unexpected SHA-256 for $([IO.Path]::GetFileName($Path))."
        }
        [IO.File]::Move($part, $Path)
    } finally { [IO.File]::Delete($part) }
}

function Assert-SiluneAttestation([string]$Path) {
    $PSNativeCommandUseErrorActionPreference = $false
    foreach ($attempt in 1..3) {
        gh attestation verify $Path --repo $env:GITHUB_REPOSITORY --signer-workflow "$env:GITHUB_REPOSITORY/.github/workflows/release.yml" --source-digest $env:GITHUB_SHA --source-ref $env:GITHUB_REF 2>$null | Out-Null
        if (!$LASTEXITCODE) { Write-Host "Verified provenance of $([IO.Path]::GetFileName($Path))."; return }
        if ($attempt -lt 3) { Start-Sleep -Seconds (3 * $attempt) }
    }
    throw "Release provenance verification failed for $([IO.Path]::GetFileName($Path))."
}

function Get-SiluneReleaseNames([string]$Version) {
    if ($Version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Invalid release version.' }
    $package = "Silune-$Version-windows-x64"
    $film = if ([version](Get-SiluneWindowsVersion $Version) -ge [version]'7.1.0') { 'silune-short.mp4' } else { 'silune-6.mp4' }
    @('Silune.exe', 'Silune.exe.sha256', 'pupue.release.json', 'pupue.sbom.json',
      "$package.msi", "$package.msi.sha256", "$package.zip", "$package.zip.sha256", $film)
}

# Build and attest the complete set; publish only the supported installer.
function Get-SilunePublicNames([string]$Version) {
    $names = @(Get-SiluneReleaseNames $Version)
    if ([version](Get-SiluneWindowsVersion $Version) -lt [version]'7.0.1') { return $names }
    return ($names | Where-Object { $_ -clike '*.msi' })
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
        $base = if ($name -clike '*.mp4') { 'media' } else { 'dist' }
        $files[$name] = (Get-FileHash -LiteralPath (Join-Path $base $name) -Algorithm SHA256 -ErrorAction Stop).Hash
    }
    Assert-SiluneReleaseHashes $Version $files
    return $files
}
