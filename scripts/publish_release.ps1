#requires -Version 7.0
# Publication is split around the separate, read-only public download job.
. "$PSScriptRoot/release_checks.ps1"

function Invoke-SiluneReleaseApi {
    param([string]$Selector, [hashtable]$Body)
    if ($env:GITHUB_ACTIONS -cne 'true' -or $env:GITHUB_REPOSITORY -cne 'kyomi-ml/Silune' -or !$env:GH_TOKEN) {
        throw 'Publication requires the Silune release workflow.'
    }
    if ($Selector -cnotmatch '^(latest|[1-9][0-9]*)?$') { throw 'Unexpected release selector.' }
    $argsHttp = @{
        Uri = "https://api.github.com/repos/$env:GITHUB_REPOSITORY/releases"
        Headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json' }
        TimeoutSec = 60
        ErrorAction = 'Stop'
    }
    if ($Selector) { $argsHttp.Uri += "/$Selector" }
    if ($Body) {
        $argsHttp.Method = if ($Selector) { 'Patch' } else { 'Post' }
        $argsHttp.Body = [Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Compress))
        $argsHttp.ContentType = 'application/json; charset=utf-8'
    } else {
        $argsHttp.MaximumRetryCount = 2
        $argsHttp.RetryIntervalSec = 3
    }
    try { Invoke-RestMethod @argsHttp } catch {
        if ($Selector -ceq 'latest' -and !$Body -and $_.Exception.Response -and
            [int]$_.Exception.Response.StatusCode -eq 404) {
            # The public repository has previews only. Never mistake a rate
            # limit, network error or permissions failure for a clean slate.
            return @{ id = 0; tag_name = '' }
        }
        throw
    }
}

function Assert-SiluneServerAssets {
    param($Release, [string]$Tag, [hashtable]$Hashes, [bool]$Draft, [bool]$Staged = $false)
    Assert-SiluneReleaseHashes $Tag.Substring(1) $Hashes
    $public = @(Get-SilunePublicNames $Tag.Substring(1))
    if ($Release.tag_name -cne $Tag -or $Release.name -cne "Silune $Tag" -or $Release.draft -ne $Draft -or
        $Release.prerelease -ne ($Staged -or $Tag.StartsWith('v0.')) -or
        $Release.assets.Count -ne $public.Count) { throw 'Unexpected GitHub release or asset count.' }
    Assert-SiluneReleaseNotes $Tag.Substring(1) $Release.body
    if ($public.Count -eq 1 -and !$Release.body.Contains($Hashes[$public[0]].ToLowerInvariant())) {
        throw 'The verified MSI digest is missing from the release notes.'
    }
    $ids = @{}
    foreach ($asset in $Release.assets) {
        if ($asset.name -cnotin $public -or $asset.state -cne 'uploaded' -or
            $asset.id -notmatch '^[1-9][0-9]*$' -or $asset.digest -ne "sha256:$($Hashes[$asset.name])") {
            throw 'The GitHub release differs from the verified set of files.'
        }
        $ids.Add($asset.name, $asset.id)
    }
    return $ids
}

function Assert-SiluneRemoteRevision([string]$Tag, [string]$Commit) {
    if ($Tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $Commit -cnotmatch '^[0-9a-f]{40}$') {
        throw 'Missing reviewed release tag or commit.'
    }
    $current = gh api "repos/$env:GITHUB_REPOSITORY/commits/$Tag" --jq .sha
    if ($LASTEXITCODE -or $current -cne $Commit) { throw 'The release tag no longer identifies the reviewed commit.' }
}

function Restore-SiluneLatest([long]$ReleaseId, [long]$PreviousId) {
    if ($ReleaseId -lt 1 -or $PreviousId -lt 0 -or $PreviousId -eq $ReleaseId) { throw 'Invalid release IDs for rollback.' }
    $current = Invoke-SiluneReleaseApi latest
    if ($current.id -eq $PreviousId) { return }
    if ($current.id -ne $ReleaseId) { throw 'Latest was changed independently. No release has been overwritten.' }
    if ($PreviousId -eq 0) {
        $null = Invoke-SiluneReleaseApi $ReleaseId @{ prerelease = $true; make_latest = 'false' }
    } else {
        $null = Invoke-SiluneReleaseApi $PreviousId @{ make_latest = 'true' }
    }
    if ((Invoke-SiluneReleaseApi latest).id -ne $PreviousId) { throw 'Could not verify the restored latest release.' }
    Write-Host "Restored latest to release $PreviousId."
}

function Publish-SiluneDraft([string]$Tag, [hashtable]$Hashes, [string]$Commit) {
    $version = $Tag.Substring(1)
    Assert-SiluneReleaseHashes $version $Hashes
    $public = @(Get-SilunePublicNames $version)
    $text = Get-Content -LiteralPath 'RELEASE_NOTES.md' -Raw -Encoding utf8
    if ($public.Count -eq 1) {
        $digest = $Hashes[$public[0]].ToLowerInvariant()
        $text = $text.Replace('<!-- msi-sha256 -->', ('`' + $digest + '`'))
        if (!$text.Contains($digest)) { throw 'The Windows download must show the verified MSI digest.' }
    }
    Assert-SiluneReleaseNotes $version $text
    $previous = Invoke-SiluneReleaseApi latest
    $staged = Test-SiluneStudioVersion $version
    if ($previous.id -lt 0 -or ($previous.id -eq 0 -and !$staged)) { throw 'Unexpected previous stable release.' }
    if ($previous.id -gt 0 -and ($previous.tag_name -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or
        [version](Get-SiluneWindowsVersion ($previous.tag_name.Substring(1))) -ge [version](Get-SiluneWindowsVersion $version))) {
        throw 'The release must advance the current stable version.'
    }
    $draft = Invoke-SiluneReleaseApi '' @{
        tag_name = $Tag; target_commitish = $Commit; name = "Silune $Tag"; body = $text
        draft = $true; prerelease = $staged; make_latest = 'false'
    }
    if (!$draft.draft -or $draft.id -lt 1 -or $draft.tag_name -cne $Tag) { throw 'GitHub did not create the requested draft.' }
    $id = [long]$draft.id
    Write-Host "Created draft $id. The previous latest is $($previous.tag_name) ($($previous.id))."
    "release_id=$id" >> $env:GITHUB_OUTPUT
    "previous_id=$($previous.id)" >> $env:GITHUB_OUTPUT
    $headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json' }
    foreach ($name in $Hashes.Keys) {
        $folder = if ($name -clike '*.mp4') { 'media' } else { 'dist' }
        $file = Join-Path $folder $name
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $Hashes[$name]) {
            throw 'A checked file changed before publication.'
        }
        if ($name -cnotin $public) {
            Assert-SiluneAttestation $file
            continue
        }
        $uri = "https://uploads.github.com/repos/$env:GITHUB_REPOSITORY/releases/$id/assets?name=$name"
        $type = switch ([IO.Path]::GetExtension($name)) {
            '.mp4' { 'video/mp4' }
            '.zip' { 'application/zip' }
            '.json' { 'application/json' }
            '.sha256' { 'text/plain' }
            default { 'application/octet-stream' }
        }
        $null = Invoke-RestMethod -Uri $uri -Method Post -Headers $headers -ContentType $type -InFile $file -TimeoutSec 180
    }
    $remote = Invoke-SiluneReleaseApi $id
    $assets = Assert-SiluneServerAssets $remote $Tag $Hashes $true $staged
    $copy = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP "silune-draft-$id")).FullName
    $headers.Accept = 'application/octet-stream'
    foreach ($name in $public) {
        $path = Join-Path $copy $name
        $url = "https://api.github.com/repos/$env:GITHUB_REPOSITORY/releases/assets/$($assets[$name])"
        Save-SiluneDownload $url $path $Hashes[$name] $headers
        Assert-SiluneAttestation $path
    }
    $checked = Invoke-SiluneReleaseApi $id
    $null = Assert-SiluneServerAssets $checked $Tag $Hashes $true $staged
    Assert-SiluneRemoteRevision $Tag $Commit
    if ($checked.body.TrimEnd().Replace([string][char]13, '') -cne $text.TrimEnd().Replace([string][char]13, '') -or
        (Invoke-SiluneReleaseApi latest).id -ne $previous.id) { throw 'Release notes or latest changed during verification.' }
    try {
        $published = Invoke-SiluneReleaseApi $id @{ draft = $false; prerelease = $staged; make_latest = 'false' }
        $null = Assert-SiluneServerAssets $published $Tag $Hashes $false $staged
        if ((Invoke-SiluneReleaseApi latest).id -ne $previous.id) { throw 'Latest moved before the public checks.' }
    } catch {
        Restore-SiluneLatest $id $previous.id
        throw
    }
}

function Complete-SilunePublication {
    param([long]$ReleaseId, [long]$PreviousId, [string]$Tag, [hashtable]$Hashes, [bool]$Verified, [string]$Commit)
    $studio = Test-SiluneStudioVersion $Tag.Substring(1)
    if (!$Verified) {
        Restore-SiluneLatest $ReleaseId $PreviousId
        if ($studio) {
            $candidate = Invoke-SiluneReleaseApi $ReleaseId
            if ($candidate.tag_name -cne $Tag) { throw 'The failed release tag changed.' }
            if (!$candidate.draft) {
                $hidden = Invoke-SiluneReleaseApi $ReleaseId @{ draft = $true; prerelease = $true; make_latest = 'false' }
                if (!$hidden.draft) { throw 'Failed download could not be withdrawn.' }
            }
        }
        return
    }
    $latest = Invoke-SiluneReleaseApi latest
    if ($latest.id -ne $PreviousId -and $latest.id -ne $ReleaseId) { throw 'Another release became latest. Refusing to replace it.' }
    try {
        Assert-SiluneRemoteRevision $Tag $Commit
        $null = Assert-SiluneServerAssets (Invoke-SiluneReleaseApi $ReleaseId) $Tag $Hashes $false ($studio -and $latest.id -ne $ReleaseId)
        if ($Tag.StartsWith('v0.')) {
            if ($latest.id -ne $PreviousId) { throw 'A preview cannot replace latest.' }
            Write-Host "Verified preview $Tag. Stable selection unchanged."
            return
        }
        if ($latest.id -ne $ReleaseId) { $null = Invoke-SiluneReleaseApi $ReleaseId @{ prerelease = $false; make_latest = 'true' } }
        $current = Invoke-SiluneReleaseApi latest
        if ($current.id -ne $ReleaseId) { throw 'Latest promotion failed.' }
        $null = Assert-SiluneServerAssets $current $Tag $Hashes $false
        Write-Host "Verified latest release $Tag."
    } catch {
        Restore-SiluneLatest $ReleaseId $PreviousId
        throw
    }
}
