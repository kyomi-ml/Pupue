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

. "$PSScriptRoot/publish_release.ps1"
# The archive changes the public download path, never the product identity.
$downloads = @{
    '4.0.0' = 'v0.4.0'; '5.0.0' = 'v0.5.0'; '6.0.0' = 'v0.6.0'
    '7.0.0' = 'v0.7.0'; '7.0.1' = 'v0.7.1'; '7.0.2' = 'v0.7.2'; '7.1.0' = 'v0.7.3'
    '0.8.0' = 'v0.8.0'; '1.0.0' = 'v1.0.0'
}
foreach ($build in $downloads.Keys) {
    if ((Get-SiluneDownloadBase $build) -cne "https://github.com/kyomi-ml/Silune/releases/download/$($downloads[$build])") {
        throw "Unexpected download route for build $build."
    }
}
Assert-Rejected { Get-SiluneDownloadBase '7.1.0/../invalid' }
foreach ($key in @('0.8.0=8.0.0','0.8.6=8.0.6','0.9.9=8.1.9','1.0.0=8.2.0','1.0.1=8.2.1')) {
    $app,$msiVersion = $key.Split('=')
    if ((Get-SiluneWindowsVersion $app) -cne $msiVersion) { throw 'Incorrect MSI upgrade ordering.' }
    $meta = @{ schema_version=3; version=$app; windows_version=$msiVersion; release_channel=$(if ($app.StartsWith('0.')) {'preview'} else {'stable'}) }
    Assert-SiluneVersionMetadata $meta $app
    $meta.windows_version = '7.1.0'
    Assert-Rejected { Assert-SiluneVersionMetadata $meta $app }
}
foreach ($bad in '0.7.3','0.8.00','0.9.65536','1.0.0-alpha','1.0.0.0') { Assert-Rejected { Get-SiluneWindowsVersion $bad } }
if ((Get-SiluneDownloadBase $archive.Tag.Substring(1)) + '/' + $archive.Zip -cne
    'https://github.com/kyomi-ml/Silune/releases/download/v0.5.0/pupue-5.0.0-windows-x64.zip') {
    throw 'The archived ZIP must keep its original filename.'
}
Write-Host 'PASS archive download tags, original package names and ordinary release routes'

$publish = Get-Content -LiteralPath (Join-Path $root '.github/workflows/release.yml') -Raw
function Test-SparseInputs([string]$WorkflowText, [string[]]$Paths) {
    $files = [regex]::Match($WorkflowText, '(?m)^          sparse-checkout: \|\r?\n((?:            [^\r\n]+\r?\n)+)').Groups[1].Value
    foreach ($path in $Paths) {
        if ($files -cnotmatch ('(?m)^            ' + [regex]::Escape($path) + '\r?$') -or
            !(Test-Path -LiteralPath (Join-Path $root $path) -PathType Leaf)) {
            throw "Required release verification input is missing from sparse checkout: $path"
        }
    }
}
$shared = @('packaging/version-map.txt', 'scripts/release_checks.ps1', 'scripts/windows_version.ps1')
Test-SparseInputs $publish ($shared + 'scripts/publish_release.ps1')
Test-SparseInputs $workflow ($shared + @('Cargo.toml', 'packaging/distribution.txt', 'scripts/published_target.ps1',
    'scripts/verify_published.ps1', 'scripts/verify_installer.ps1', 'scripts/test_silune.ps1',
    'scripts/test_studio_ui.ps1', 'scripts/test_studio_exe.ps1', 'scripts/test_studio_media.py'))
Assert-Rejected { Test-SparseInputs ($workflow.Replace('scripts/test_studio_ui.ps1','')) @('scripts/test_studio_ui.ps1') }
Write-Host 'PASS all inputs for sparse public verification and promotion are present'
if ($publish -notmatch '(?ms)^  verify-public-downloads:\s+needs: release\s+permissions:\s+contents: read\s+attestations: read\s+uses: \./\.github/workflows/verify-published\.yml' -or
    $publish -notmatch '(?s)Assert-SiluneChannelReview.+Assert-SiluneReleaseNotes.+Validate release tag, version and secrets.+check_distribution.mjs.+Assert-SiluneSigningPolicy.+Get-SiluneReleaseHashes.+Publish-SiluneDraft.+verify-public-downloads:.+Complete-SilunePublication') {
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
$signed = @{ TimeStamperCertificate = @{'id'=1}; SignerCertificate = @{ Thumbprint = 'matching' } }
Assert-SilunePublisher $signed $signed
Assert-Rejected { Assert-SilunePublisher $signed (@{ TimeStamperCertificate = $null; SignerCertificate = $signed.SignerCertificate }) }
Assert-Rejected { Assert-SilunePublisher $signed (@{ TimeStamperCertificate = @{'id'=1}; SignerCertificate = @{Thumbprint='other'} }) }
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

# The publishing path runs against isolated files and a simulated GitHub API.
& {
    Set-StrictMode -Version Latest
    if ((Get-SiluneReleaseNames '7.0.2') -cnotcontains 'silune-6.mp4' -or
        (Get-SiluneReleaseNames '7.1.0') -cnotcontains 'silune-short.mp4') { throw 'Wrong preview for this version' }
    $version = '7.1.0'
    $tag = "v$version"
    $base = "https://github.com/kyomi-ml/Silune/releases/download/$tag"
    $notes = "## Silune $version · Windows x64`n"
    $notes += "[MSI]($base/Silune-$version-windows-x64.msi) <!-- msi-sha256 -->"
    Assert-SiluneReleaseNotes $version $notes
    Assert-Rejected { Assert-SiluneReleaseNotes $version "$notes [ZIP]($base/Silune-$version-windows-x64.zip)" }
    Assert-Rejected { Assert-SiluneReleaseNotes $version "$notes [EXE]($base/Silune.exe)" }
    foreach ($flag in 'RC2','Кандидат','candidate','QA','beta',"$base/Silune-6.0.0-windows-x64.msi",
        'https://github.com/kyomi-ml/Silune/releases/tag/v6.0.0','https://github.com/kyomi-ml/Silune/releases/latest') {
        Assert-Rejected { Assert-SiluneReleaseNotes $version "$notes $flag" }
    }
    Assert-Rejected { Assert-SiluneReleaseNotes $version ($notes.Replace('.msi', '.exe')) }
    Assert-Rejected { Assert-SiluneReleaseNotes $version ($notes.Replace('## Silune 7', '## Silune 6')) }
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $work = Join-Path $temp ('silune-publish-test-' + [guid]::NewGuid().ToString('N'))
    $output = $env:GITHUB_OUTPUT
    $runner = $env:RUNNER_TEMP
    [void][IO.Directory]::CreateDirectory($work)
    Push-Location -LiteralPath $work
    try {
        $env:RUNNER_TEMP = $work
        $env:GITHUB_OUTPUT = Join-Path $work 'outputs'
        foreach ($dir in 'dist','media','packaging','docs/engineering') { [void][IO.Directory]::CreateDirectory((Join-Path $work $dir)) }
        Set-Content packaging/distribution.txt 'desktop-only'
        Set-Content docs/engineering/DISTRIBUTION-REVIEW.md 'Review status: pending'
        Assert-Rejected { Assert-SiluneChannelReview $work }
        Set-Content docs/engineering/DESKTOP-DISTRIBUTION-REVIEW.md 'Review status: approved'
        if ((Assert-SiluneChannelReview $work) -cne 'desktop-only') { throw 'Incorrect distribution review selected.' }
        Set-Content packaging/distribution.txt 'bundled'
        Assert-Rejected { Assert-SiluneChannelReview $work }
        Set-Content packaging/distribution.txt 'unknown'
        Assert-Rejected { Assert-SiluneChannelReview $work }
        Set-Content RELEASE_NOTES.md $notes
        foreach ($name in Get-SiluneReleaseNames $version) {
            $folder = if ($name -clike '*.mp4') { 'media' } else { 'dist' }
            Set-Content -LiteralPath (Join-Path $folder $name) -Value $name
        }
        $fixture = Get-SiluneReleaseHashes $version
        $state = @{ latest = 11; calls = 0; checked = 0; uploaded = @{}; corrupt = $true; forceFail = $false; eof = $true }
        $old = @{ id = 11; tag_name = 'v6.0.0' }
        function Invoke-SiluneReleaseApi {
            param($Selector, $Body)
            if (!$Selector) {
                if (!$Body.draft -or $Body.make_latest -cne 'false') { throw 'Expected a private draft.' }
                $state.calls++
                $state.checked = 0
                $state.uploaded = @{}
                $state.release = $Body + @{ id = (11 + $state.calls); assets = @() }
                return $state.release
            }
            if ($Selector -eq 'latest') {
                if ($state.latest -eq 0) { return @{ id=0; tag_name='' } }
                $Selector = $state.latest
            }
            if ($Body -and $Body.ContainsKey('draft')) {
                if ($state.checked -ne 9 -or $Body.make_latest -cne 'false') {
                    throw 'Attempted to publish before all draft assertions.'
                }
                $state.release.draft = $Body.draft
                $state.release.prerelease = $Body.prerelease
            } elseif ($Body -and $Body.make_latest -ceq 'true') {
                $state.latest = $Selector
                if ($Selector -ne $old.id) { $state.release.prerelease = $Body.prerelease }
                if ($state.forceFail -and $Selector -ne $old.id) { throw 'Simulated failure after PATCH.' }
            } elseif ($Body -and $Body.prerelease) {
                $state.release.prerelease = $true
                if ($state.latest -eq $Selector) { $state.latest = 0 }
            }
            if ($Selector -eq $old.id) { return $old }
            if ($Selector -ne $state.release.id) { throw 'Unknown test release.' }
            return $state.release
        }
        function Invoke-RestMethod {
            param($Uri, $Method, $Headers, $ContentType, $InFile, $TimeoutSec)
            if ($Method -ne 'Post' -or !$state.release.draft) { throw 'Invalid draft upload.' }
            $id = $state.uploaded.Count + 1
            $name = [IO.Path]::GetFileName($InFile)
            $state.uploaded[$id] = $InFile
            $state.release.assets += @{ name=$name; id=$id; state='uploaded'; digest="sha256:$($fixture[$name])" }
        }
        function Invoke-WebRequest {
            param($Uri, $Headers, $OutFile, $TimeoutSec, $ErrorAction)
            if ($state.eof) { $state.eof = $false; throw 'Simulated TLS EOF' }
            $id = [int]$Uri.Split('/')[-1]
            if ($state.corrupt) { Set-Content -LiteralPath $OutFile -Value 'bad' }
            else { Copy-Item -LiteralPath $state.uploaded[$id] -Destination $OutFile }
        }
        function Assert-SiluneAttestation([string]$Path) { $state.checked++ }
        function gh { $global:LASTEXITCODE = 0; return ('a' * 40) }
        Assert-Rejected { Publish-SiluneDraft $tag $fixture ('a' * 40) 6>$null }
        if ($state.eof -or !$state.release.draft -or $state.latest -ne 11) { throw 'A damaged draft became public.' }
        $state.corrupt = $false
        Publish-SiluneDraft $tag $fixture ('a' * 40) 6>$null
        if ($state.release.draft -or $state.latest -ne 11 -or $state.checked -ne 9) { throw 'Public checks were bypassed.' }
        $msi = "Silune-$version-windows-x64.msi"
        if ($state.uploaded.Count -ne 1 -or $state.release.assets[0].name -cne $msi -or
            !$state.release.body.Contains($fixture[$msi].ToLowerInvariant())) {
            throw 'The public release needs one MSI and its exact digest in the notes.'
        }
        $extra = $state.release.Clone()
        $extra.assets += @{ name='Silune.exe'; id=2; state='uploaded'; digest="sha256:$($fixture['Silune.exe'])" }
        Assert-Rejected { Assert-SiluneServerAssets $extra $tag $fixture $false }
        $extra.assets = @($extra.assets[1])
        Assert-Rejected { Assert-SiluneServerAssets $extra $tag $fixture $false }
        $extra = $state.release.Clone()
        $extra.body = $notes
        Assert-Rejected { Assert-SiluneServerAssets $extra $tag $fixture $false }
        $id = $state.release.id
        $commit = 'a' * 40
        Assert-Rejected { Complete-SilunePublication $id 11 $tag $fixture $true ('b' * 40) }
        Complete-SilunePublication $id 11 $tag $fixture $false $commit
        if ($state.latest -ne 11) { throw 'Unverified public downloads became latest.' }
        $state.forceFail = $true
        Assert-Rejected { Complete-SilunePublication $id 11 $tag $fixture $true $commit 6>$null }
        if ($state.latest -ne 11) { throw 'Failed promotion did not roll back.' }
        $state.forceFail = $false
        Complete-SilunePublication $id 11 $tag $fixture $true $commit 6>$null
        if ($state.latest -ne $id) { throw 'Promotion failed.' }
        $state.release.assets[0].digest = 'wrong'
        Assert-Rejected { Complete-SilunePublication $id 11 $tag $fixture $true $commit 6>$null }
        if ($state.latest -ne 11) { throw 'An unexpected asset retained latest.' }
        $state.latest = 0
        foreach ($version in @('0.8.0','0.9.9','1.0.0')) {
            $tag = "v$version"
            $base = "https://github.com/kyomi-ml/Silune/releases/download/$tag"
            $label = if ($version.StartsWith('0.')) { 'Preview' } else { 'Windows x64' }
            $notes = "## Silune $version · $label" + [Environment]::NewLine
            $notes += "[MSI]($base/Silune-$version-windows-x64.msi) <!-- msi-sha256 -->"
            Set-Content RELEASE_NOTES.md $notes
            foreach ($name in Get-SiluneReleaseNames $version) {
                $folder = if ($name -clike '*.mp4') { 'media' } else { 'dist' }
                Set-Content -LiteralPath (Join-Path $folder $name) -Value $name
            }
            $fixture = Get-SiluneReleaseHashes $version
            Publish-SiluneDraft $tag $fixture $commit 6>$null
            $id = $state.release.id
            if (!$state.release.prerelease -or $state.latest -ne 0 -or $state.release.assets.Count -ne 1) {
                throw 'Expected a single, staged MSI before public checks.'
            }
            if ($version -eq '0.8.0') {
                Complete-SilunePublication $id 0 $tag $fixture $false $commit
                if (!$state.release.draft -or $state.latest -ne 0) { throw 'Failed preview remained public.' }
            } elseif ($version -eq '0.9.9') {
                Complete-SilunePublication $id 0 $tag $fixture $true $commit
                if (!$state.release.prerelease -or $state.latest -ne 0) { throw 'Preview became stable.' }
            } else {
                $state.forceFail = $true
                Assert-Rejected { Complete-SilunePublication $id 0 $tag $fixture $true $commit 6>$null }
                if (!$state.release.prerelease -or $state.latest -ne 0) { throw 'Initial promotion was not rolled back.' }
                $state.forceFail = $false
                Complete-SilunePublication $id 0 $tag $fixture $true $commit
                if ($state.release.prerelease -or $state.latest -ne $id) { throw 'First stable release failed.' }
            }
        }
        Write-Host 'PASS Studio version map, failed preview withdrawal, no previous latest, first stable release'
        Write-Host 'PASS separate review gates, release notes, private draft, re-download, latest promotion and rollback'
    } finally {
        Pop-Location
        $env:GITHUB_OUTPUT = $output
        $env:RUNNER_TEMP = $runner
        $path = Get-Item -LiteralPath $work -Force
        if ($path.Parent.FullName -ine $temp -or $path.Name -cnotmatch '^silune-publish-test-[a-f0-9]{32}$' -or
            ($path.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected test directory.' }
        Remove-Item -LiteralPath $path.FullName -Recurse -Force
    }
}
