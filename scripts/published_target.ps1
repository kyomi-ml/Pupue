#requires -Version 7.0
param(
    [string]$SourceRef,
    [string]$PackageVersion,
    [string]$ExeSha256,
    [string]$ZipSha256,
    [switch]$Archive
)

$ErrorActionPreference = 'Stop'
if ($Archive) {
    if ($SourceRef -cne 'refs/heads/master' -or $ExeSha256 -or $ZipSha256) {
        throw 'For the historical check select master, archive_5=true and no digest inputs.'
    }
    return @{
        Tag = 'v5.0.0'
        Exe = 'pupue.exe'
        Zip = 'pupue-5.0.0-windows-x64.zip'
        ExeHash = '04ee8e62d559c270b203b599bf245fe70026cee6e6b89042148306afca457965'
        ZipHash = 'b4a0ceb3c1314d74fd96b09249f71ec9eda297bdcca050d614e99572adcb3620'
        Attest = $false
    }
}
if ($PackageVersion -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z' -or $SourceRef -cne "refs/tags/v$PackageVersion") {
    throw 'Select the published vX.Y.Z tag matching Cargo.toml.'
}
if ($ExeSha256 -notmatch '\A[a-f0-9]{64}\z' -or $ZipSha256 -notmatch '\A[a-f0-9]{64}\z') {
    throw 'Provide independently reviewed SHA-256 values for the EXE and ZIP.'
}
return @{
    Tag = "v$PackageVersion"
    Exe = 'Silune.exe'
    Zip = "Silune-$PackageVersion-windows-x64.zip"
    ExeHash = $ExeSha256
    ZipHash = $ZipSha256
    Attest = $true
}
