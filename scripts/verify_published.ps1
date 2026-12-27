#requires -Version 7.0
# GitHub Actions only. This step verifies downloads and never executes them.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/release_checks.ps1"

$cargo = Get-Content -LiteralPath Cargo.toml -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Missing package version.' }
$package = $Matches[1]
$ref = $env:GITHUB_REF
$reviewed = @{}
if ($env:PUBLISHED_TAG) {
    $ref = "refs/tags/$env:PUBLISHED_TAG"
    $head = (git rev-parse HEAD).Trim()
    if ($LASTEXITCODE -or $env:TAGGED_COMMIT -cne $head -or
        ($env:GITHUB_REF -cne 'refs/heads/master' -and ($ref -cne $env:GITHUB_REF -or $head -cne $env:GITHUB_SHA))) {
        throw 'The verified checkout does not match the published source.'
    }
    if ($env:SIGNED -notin '0', '1') { throw 'Missing signing decision from the release job.' }
    $reviewed = $env:REVIEWED_FILES | ConvertFrom-Json -AsHashtable
    Assert-SiluneReleaseHashes $package $reviewed
    $env:EXE_SHA256 = $reviewed['Silune.exe']
    $env:ZIP_SHA256 = $reviewed["Silune-$package-windows-x64.zip"]
}
$target = & "$PSScriptRoot/published_target.ps1" $ref $package $env:EXE_SHA256 $env:ZIP_SHA256 -Archive:($env:ARCHIVE_5 -eq 'true')
$version = $target.Tag.Substring(1)
$base = "https://github.com/$env:GITHUB_REPOSITORY/releases/download/$($target.Tag)"
$downloads = if ($target.Attest) { Get-SiluneReleaseNames $version } else { $target.Exe, $target.Zip }
$reviewed[$target.Exe] = $target.ExeHash
$reviewed[$target.Zip] = $target.ZipHash
$public = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'silune-public')).FullName
foreach ($name in $downloads) {
    $path = Join-Path $public $name
    Invoke-WebRequest -Uri "$base/$name" -OutFile $path -MaximumRetryCount 3 -RetryIntervalSec 3 -TimeoutSec 90
    if ($reviewed.ContainsKey($name) -and (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $reviewed[$name]) {
        throw "Unexpected SHA-256 for $name"
    }
    if ($target.Attest) {
        foreach ($attempt in 1..3) {
            gh attestation verify $path --repo $env:GITHUB_REPOSITORY --signer-workflow "$env:GITHUB_REPOSITORY/.github/workflows/release.yml" --source-digest $env:GITHUB_SHA --source-ref $env:GITHUB_REF
            if (!$LASTEXITCODE) { break }
            if ($attempt -eq 3) { throw "Release provenance verification failed for $name." }
            Start-Sleep -Seconds (3 * $attempt)
        }
    }
}

if ($target.Attest) {
    $exeStatus = (Get-AuthenticodeSignature -LiteralPath (Join-Path $public $target.Exe)).Status
    $msiStatus = (Get-AuthenticodeSignature -LiteralPath (Join-Path $public "Silune-$version-windows-x64.msi")).Status
    $expected = if ($env:PUBLISHED_TAG) { $env:SIGNED } elseif ($exeStatus -eq 'Valid') { '1' } else { '0' }
    Assert-SiluneSigningPolicy $expected $exeStatus $msiStatus ($env:REQUIRE_AUTHENTICODE -eq 'true')
    "PUBLIC_DIR=$public" >> $env:GITHUB_ENV
}
$dir = Join-Path $env:RUNNER_TEMP 'portable'
Expand-Archive -LiteralPath (Join-Path $public $target.Zip) -DestinationPath $dir
$exe = Join-Path $dir $target.Exe
if ((Get-FileHash -LiteralPath $exe).Hash -ne $target.ExeHash) {
    throw 'The portable EXE differs from the standalone EXE.'
}
if ((Get-Item -LiteralPath $exe).VersionInfo.FileVersion -ne "$version.0") {
    throw 'The Windows file version does not match the release.'
}
"VERIFIED_EXE=$exe" >> $env:GITHUB_ENV
