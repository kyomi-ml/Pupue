#requires -Version 7.0
# GitHub Actions only. The MSI path installs on a disposable hosted runner
# after its named download, SHA-256 and exact workflow attestation all agree.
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
    if ([version](Get-SiluneWindowsVersion $package) -ge [version]'7.0.1') {
        $env:MSI_SHA256 = $reviewed["Silune-$package-windows-x64.msi"]
    } else {
        $env:ZIP_SHA256 = $reviewed["Silune-$package-windows-x64.zip"]
    }
}
if ($env:ARCHIVE_5 -eq 'true' -and $env:MSI_SHA256) { throw 'The archived check has its own pinned files.' }
if ($env:ARCHIVE_5 -ne 'true' -and [version](Get-SiluneWindowsVersion $package) -ge [version]'7.0.1') {
    & "$PSScriptRoot/verify_installer.ps1" -Version $package -SourceRef $ref -Reviewed $reviewed
    return
}
$target = & "$PSScriptRoot/published_target.ps1" $ref $package $env:EXE_SHA256 $env:ZIP_SHA256 -Archive:($env:ARCHIVE_5 -eq 'true')
$version = $target.Tag.Substring(1)
$base = Get-SiluneDownloadBase $version $env:GITHUB_REPOSITORY
$downloads = if ($target.Attest) { Get-SiluneReleaseNames $version } else { $target.Exe, $target.Zip }
$reviewed[$target.Exe] = $target.ExeHash
$reviewed[$target.Zip] = $target.ZipHash
$public = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'silune-public')).FullName
foreach ($name in $downloads) {
    $path = Join-Path $public $name
    Save-SiluneDownload "$base/$name" $path $reviewed[$name]
    if ($target.Attest) { Assert-SiluneAttestation $path }
}

if ($target.Attest) {
    $exeSignature = Get-AuthenticodeSignature -LiteralPath (Join-Path $public $target.Exe)
    $msiSignature = Get-AuthenticodeSignature -LiteralPath (Join-Path $public "Silune-$version-windows-x64.msi")
    $expected = if ($env:PUBLISHED_TAG) { $env:SIGNED } elseif ($exeSignature.Status -eq 'Valid') { '1' } else { '0' }
    Assert-SiluneSigningPolicy $expected $exeSignature.Status $msiSignature.Status ($env:REQUIRE_AUTHENTICODE -eq 'true')
    if ($expected -eq '1') { Assert-SilunePublisher $exeSignature $msiSignature }
    "PUBLIC_DIR=$public" >> $env:GITHUB_ENV
}
$dir = Join-Path $env:RUNNER_TEMP 'portable'
Expand-Archive -LiteralPath (Join-Path $public $target.Zip) -DestinationPath $dir
$exe = Join-Path $dir $target.Exe
if ((Get-FileHash -LiteralPath $exe).Hash -ne $target.ExeHash) {
    throw 'The portable EXE differs from the standalone EXE.'
}
$info = (Get-Item -LiteralPath $exe).VersionInfo
if ($info.FileVersion -ne "$(Get-SiluneWindowsVersion $version).0" -or ($target.Attest -and $info.ProductVersion -ne "$version.0")) {
    throw 'The Windows file version does not match the release.'
}
"VERIFIED_EXE=$exe" >> $env:GITHUB_ENV
