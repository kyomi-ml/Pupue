#requires -Version 7.0
# Run without credentials, network calls or a Windows desktop.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$workflow = Get-Content -LiteralPath (Join-Path $root '.github/workflows/verify-published.yml') -Raw
$triggers = [regex]::Match($workflow, '(?ms)^on:\s*\r?\n(.+?)(?=^\S)').Groups[1].Value
if ($triggers -notmatch '(?m)^  workflow_dispatch:' -or $triggers -notmatch '(?m)^  workflow_call:' -or
    $triggers -match '(?m)^  (push|release|pull_request):') {
    throw 'Do not download assets on a tag or branch push. Verify only after publication.'
}

$resolve = Join-Path $PSScriptRoot 'published_target.ps1'
$digest = 'a' * 64
function Assert-Rejected([scriptblock]$Operation) {
    try { & $Operation | Out-Null } catch { return }
    throw "Invalid release request was accepted: $Operation"
}

foreach ($version in '6.0.1', '6.2.0', '6.12.37') {
    $request = & $resolve "refs/tags/v$version" $version $digest $digest
    if ($request.Tag -cne "v$version" -or $request.Exe -cne 'Silune.exe' -or
        $request.Zip -cne "Silune-$version-windows-x64.zip" -or !$request.Attest) {
        throw 'A Silune tag must select the matching Windows assets and require provenance.'
    }
}
Assert-Rejected { & $resolve 'refs/heads/master' '6.2.0' $digest $digest }
Assert-Rejected { & $resolve 'refs/tags/v6.2.0' '6.1.0' $digest $digest }
Assert-Rejected { & $resolve 'refs/tags/v6.2.0' '6.2.0' '' $digest }
Assert-Rejected { & $resolve 'refs/tags/v6.2.0' '6.2.0' $digest ($digest + '0') }
Assert-Rejected { & $resolve 'refs/tags/v6.2.0' '6.2.0' '' '' -Archive }
Assert-Rejected { & $resolve 'refs/heads/master' '6.2.0' $digest $digest -Archive }
$archive = & $resolve 'refs/heads/master' '6.2.0' '' '' -Archive
if ($archive.Tag -cne 'v5.0.0' -or $archive.Exe -cne 'pupue.exe' -or $archive.Attest) {
    throw 'The archived build must stay separate from the current release.'
}
Write-Host 'PASS publish triggers, version selection, reviewed SHA-256 inputs and explicit archive'

. "$PSScriptRoot/release_checks.ps1"
$publish = Get-Content -LiteralPath (Join-Path $root '.github/workflows/release.yml') -Raw
if ($publish -notmatch '(?ms)^  verify-public-downloads:\s+needs: release\s+permissions:\s+contents: read\s+attestations: read\s+uses: \./\.github/workflows/verify-published\.yml' -or
    $publish -notmatch '(?s)Assert-SiluneDistributionReview.+Validate release tag, version and secrets.+Assert-SiluneSigningPolicy.+Get-SiluneReleaseHashes.+Publish GitHub Release') {
    throw 'Check distribution and signatures before upload, then verify the public release on a read-only runner.'
}
$qa = Get-Content -LiteralPath (Join-Path $root '.github/workflows/clean-qa.yml') -Raw
if ($qa -match 'secrets\.|contents: write|id-token: write|action-gh-release|upload-artifact|Assert-SiluneDistributionReview') {
    throw 'The independent QA build must run without a signing key, distribution approval or publication.'
}
Assert-SiluneDistributionReview @('# Review', 'Review status: approved')
Assert-Rejected { Assert-SiluneDistributionReview @() }
Assert-Rejected { Assert-SiluneDistributionReview @('Review status: pending') }
Assert-Rejected { Assert-SiluneDistributionReview @('Review status: approved', 'Review status: pending') }
Assert-Rejected { Assert-SiluneDistributionReview @('Review status: approved later') }
Assert-SiluneSigningPolicy '1' 'Valid' 'Valid' $true
Assert-SiluneSigningPolicy '0' 'NotSigned' 'NotSigned' $false
Assert-Rejected { Assert-SiluneSigningPolicy '0' 'NotSigned' 'NotSigned' $true }
Assert-Rejected { Assert-SiluneSigningPolicy '1' 'NotSigned' 'Valid' $false }
Assert-Rejected { Assert-SiluneSigningPolicy '1' 'Valid' 'HashMismatch' $true }
Assert-Rejected { Assert-SiluneSigningPolicy '0' 'Valid' 'NotSigned' $false }
Assert-Rejected { Assert-SiluneSigningPolicy '' 'Valid' 'Valid' $false }
$files = @{}
foreach ($name in Get-SiluneReleaseNames '6.2.0') { $files[$name] = $digest }
$files = $files | ConvertTo-Json -Compress | ConvertFrom-Json -AsHashtable
Assert-SiluneReleaseHashes '6.2.0' $files
Assert-Rejected { Assert-SiluneReleaseHashes '6.1.0' $files }
$files['pupue.release.json'] = 'bad'
Assert-Rejected { Assert-SiluneReleaseHashes '6.2.0' $files }
$files.Remove('pupue.release.json')
Assert-Rejected { Assert-SiluneReleaseHashes '6.2.0' $files }
Write-Host 'PASS distribution review, independent QA, signing channels, published asset set and workflow order'
