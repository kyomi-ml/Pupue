#requires -Version 7.0
# Run without credentials, network calls or a Windows desktop.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$workflow = Get-Content -LiteralPath (Join-Path $root '.github/workflows/verify-published.yml') -Raw
$triggers = [regex]::Match($workflow, '(?ms)^on:\s*\r?\n(.+?)(?=^\S)').Groups[1].Value
if ($triggers -notmatch '(?m)^  workflow_dispatch:' -or $triggers -match '(?m)^  (push|release|pull_request):') {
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
