[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Release,
    [Parameter(Mandatory)][string]$Results,
    [ValidateSet('10', '11')][string]$ExpectedWindows,
    [Alias('WindowSeconds')][ValidateRange(0, 600)][int]$ConsoleSeconds = 0,
    [string]$BoardProfile,
    [ValidateRange(1, 900)][int]$BoardSeconds = 360,
    [switch]$RequireSignature
)

$ErrorActionPreference = 'Stop'
$releasePath = (Resolve-Path -LiteralPath $Release).Path
$exe = Join-Path $releasePath 'pupue.exe'
$os = Get-CimInstance Win32_OperatingSystem
$build = [int]$os.BuildNumber
if ($os.ProductType -ne 1 -or $build -lt 10240) { throw 'Run this check on Windows 10 or Windows 11 desktop.' }
$windows = if ($build -ge 22000) { '11' } else { '10' }
if ($ExpectedWindows -and $windows -ne $ExpectedWindows) { throw "Expected Windows $ExpectedWindows, found Windows $windows." }

$manifestFile = Join-Path $releasePath 'pupue.release.json'
$manifest = Get-Content -LiteralPath $manifestFile -Raw | ConvertFrom-Json
if ($manifest.schema_version -ne 1 -or $manifest.product -ne 'Pupue' -or
    $manifest.platform -ne 'windows-x64' -or $manifest.variant -ne 'pupue' -or
    $manifest.signature.state -notin @('signed', 'self-signed', 'unsigned') -or
    -not $manifest.files.'pupue.exe' -or -not $manifest.files.'pupue.exe.sha256') {
    throw 'The release manifest is incomplete or unsupported.'
}
foreach ($file in $manifest.files.PSObject.Properties) {
    if ($file.Name -notmatch '^pupue\.exe(\.sha256)?$' -or
        $file.Value -notmatch '^[0-9a-f]{64}$') { throw 'Invalid release manifest entry.' }
    $actual = (Get-FileHash -LiteralPath (Join-Path $releasePath $file.Name)).Hash
    if ($actual -ne $file.Value) { throw "SHA-256 mismatch for $($file.Name)." }
}
$checksum = (Get-Content -LiteralPath (Join-Path $releasePath 'pupue.exe.sha256') -Raw).Trim()
if ($checksum -ne "$($manifest.files.'pupue.exe')  pupue.exe") { throw 'The sidecar digest and release manifest differ.' }
if ((Get-Item -LiteralPath $exe).VersionInfo.FileVersion -ne $manifest.version) { throw 'Incorrect executable version.' }
$signature = Get-AuthenticodeSignature -LiteralPath $exe
if ($RequireSignature -or $manifest.signature.state -eq 'signed') {
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $manifest.signature.thumbprint -or
        -not $signature.TimeStamperCertificate) { throw 'A trusted, timestamped release signature was required.' }
} elseif ($manifest.signature.state -eq 'self-signed') {
    & "$PSScriptRoot\verify_local_signature.ps1" -Path $exe -Thumbprint $manifest.signature.thumbprint
} elseif ($signature.Status -ne 'NotSigned') {
    throw 'The release manifest declared an unsigned executable.'
}

$resultPath = (New-Item -ItemType Directory -Force -Path $Results).FullName
$isolatedProfile = (New-Item -ItemType Directory -Path (Join-Path $resultPath ([guid]::NewGuid().ToString('N')))).FullName
$logs = Join-Path $isolatedProfile 'run.log'
$originalAppData = $env:LOCALAPPDATA

function Invoke-Pupue([string[]]$Arguments) {
    Add-Content -LiteralPath $logs -Value ($Arguments -join ' ')
    & $exe @Arguments 2>&1 | Out-File -LiteralPath $logs -Append -Encoding utf8
    if ($LASTEXITCODE -ne 0) { throw "Pupue returned exit code $LASTEXITCODE. See $logs." }
}

try {
    $env:LOCALAPPDATA = $isolatedProfile
    Invoke-Pupue @('--version')
    if (Test-Path -LiteralPath (Join-Path $releasePath 'config.json')) { throw 'Test only a clean distribution without a user profile.' }
    Invoke-Pupue @('--selftest')
    $initial = Get-Content -Raw -LiteralPath (Join-Path $isolatedProfile 'Pupue/config.json') | ConvertFrom-Json
    if ($initial.dry_run -ne $true -or $initial.auth_key -or $initial.auth_key_protected) { throw 'Unexpected initial configuration.' }
    if (-not (Test-Path -LiteralPath (Join-Path $isolatedProfile 'Pupue/config.json')) -and
        -not (Test-Path -LiteralPath (Join-Path $releasePath 'config.json'))) { throw 'First launch did not create an isolated profile.' }
    Invoke-Pupue @('--licenses')
    Invoke-Pupue @('--usb-info')
    $profileDir = New-Item -ItemType Directory -Path (Join-Path $isolatedProfile 'profile')
    $profile = Join-Path $profileDir.FullName 'config.json'
    Set-Content -LiteralPath $profile -Encoding utf8 -Value '{"dry_run":true,"zone":5}'
    Invoke-Pupue @('--seal-config', '--config', $profile)
    Invoke-Pupue @('--profile-history', '--config', $profile)
    $revision = Get-ChildItem -LiteralPath (Join-Path $profileDir.FullName '.config.json.history') -Filter '*.json' -File | Select-Object -First 1
    if (-not $revision) { throw 'The application did not preserve the previous profile.' }
    Invoke-Pupue @('--profile-diff', $revision.BaseName, '--config', $profile)
    Invoke-Pupue @('--restore-profile', $revision.BaseName, '--config', $profile)
    Invoke-Pupue @('--protect-profile', '--config', $profile)
    $stored = Get-Content -Raw -LiteralPath $profile | ConvertFrom-Json
    if ($stored.auth_key -or -not $stored.auth_key_protected -or $stored.config_seal -notlike 'v3:*') {
        throw 'Controller key or profile seal migration failed.'
    }
    Invoke-Pupue @('--selftest', '--config', $profile)
    Invoke-Pupue @('--doctor', '--config', $profile)
    if ($manifest.signature.state -eq 'self-signed') {
        Invoke-Pupue @('--recovery', '--config', $profile)
        Invoke-Pupue @('--create-point', '--config', $profile)
        Invoke-Pupue @('--list-points')
        $points = @(Get-ChildItem -LiteralPath (Join-Path $isolatedProfile 'Pupue/restore-points') -Directory)
        if ($points.Count -ne 1) { throw 'Restore point missing.' }
        $restoreTo = Join-Path $isolatedProfile 'recovered'
        Invoke-Pupue @('--inspect-point', $points[0].Name, '--config', $profile)
        Invoke-Pupue @('--restore-point', $points[0].Name, $restoreTo, '--config', $profile)
        foreach ($name in @('pupue.exe', 'config.json')) {
            $expected = if ($name -eq 'pupue.exe') { $exe } else { $profile }
            if ((Get-FileHash -LiteralPath (Join-Path $restoreTo $name)).Hash -ne (Get-FileHash -LiteralPath $expected).Hash) {
                throw "Restore check failed for $name"
            }
        }
    }
    $invalid = Join-Path $profileDir.FullName 'invalid.json'
    foreach ($case in @('missing', 'json', 'seal')) {
        if ($case -eq 'json') { Set-Content -LiteralPath $invalid -Value '{' -Encoding utf8 }
        if ($case -eq 'seal') { Set-Content -LiteralPath $invalid -Value '{"config_seal":"wrong"}' -Encoding utf8 }
        & $exe --selftest --config $invalid | Out-File -LiteralPath $logs -Append -Encoding utf8
        if ($LASTEXITCODE -ne 1) { throw "Expected a failing self-test for $case." }
    }

    $reports = New-Item -ItemType Directory -Force -Path (Join-Path $isolatedProfile 'Pupue/reports')
    for ($index = 1; $index -le 2; $index++) {
        $reportName = "pupue-2020010$index-000000-000000.json"
        $report = [ordered]@{
            kind = 'pupue-diagnostics'; schema_version = 1; saved_at = "2020-01-0${index}T00:00:00+00:00"
            measurements = @{capture = @{samples = 256; p50_ms = $index; p95_ms = $index + 2}}
        }
        $report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $reports.FullName $reportName) -Encoding utf8
    }
    $before, $after = @(Get-ChildItem -LiteralPath $reports.FullName -Filter '*.json' | Sort-Object Name | ForEach-Object FullName)
    Invoke-Pupue @('--compare-reports', $before, $after)
    Invoke-Pupue @('--report-trends')
    if ($ConsoleSeconds -gt 0) {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        Invoke-Pupue @('--dry-run', '--seconds', $ConsoleSeconds.ToString(), '--config', $profile)
        if ($timer.Elapsed.TotalSeconds -lt $ConsoleSeconds - 0.1) { throw 'The console session ended before the test interval.' }
        $resultLine = Get-Content -LiteralPath $logs -Encoding utf8 | Where-Object { $_ -like 'PUPUE_CAPTURE *' } | Select-Object -Last 1
        if (-not $resultLine) { throw 'Capture result missing.' }
        $capture = $resultLine.Substring(14) | ConvertFrom-Json
        $capture | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $isolatedProfile 'capture-observed.json') -Encoding utf8
        if (-not $capture.ok -or $capture.frames -le 0 -or $capture.errors -gt 0 -or
            $capture.duration_s -lt ($ConsoleSeconds - 0.1) -or $capture.stalls -gt 0 -or
            $capture.last_frame_ms -gt 1000 -or $capture.max_gap_ms -gt 1000) {
            throw "Capture failed quality checks. Frames $($capture.frames), errors $($capture.errors), stalls $($capture.stalls), max gap $($capture.max_gap_ms) ms. See $logs."
        }
        $capture | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $resultPath 'capture.json') -Encoding utf8
    }
    if ($BoardProfile) {
        $boardConfig = (Resolve-Path -LiteralPath $BoardProfile).Path
        Invoke-Pupue @('--mouse-bench', 'board', '--seconds', $BoardSeconds.ToString(), '--config', $boardConfig)
    }
    "Pupue $($manifest.version) passed on Windows $windows build $build. Signature: $($signature.Status)."
    "Log: $logs"
} finally {
    $env:LOCALAPPDATA = $originalAppData
}
