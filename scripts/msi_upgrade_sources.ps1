#requires -Version 7.0
# Offline inputs shared by CI, the release job and the matrix regression test.
# Public aliases affect the download URL only, never the installed version.
. (Join-Path $PSScriptRoot 'release_checks.ps1')

function Get-SiluneUpgradeTarget {
    $cargo = Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\Cargo.toml') -Raw
    if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
    return $Matches[1]
}

function Get-SiluneUpgradeSources {
    param([string]$Target = (Get-SiluneUpgradeTarget), [string]$FromTag)
    $previous = [ordered]@{
        '4.0.0' = 'dde123b7a60e7ee3c43db03ba3fc85a49ff6261000e7a842cb703c1a7339529c'
        '5.0.0' = '2f49bda9e9c2f593384a6f89589bb98b4052a8fbbfea3828b9efecee18e441cd'
        '6.0.0' = 'bde099f0f9c6632b7d38e39c1c791c38a1495dda53d26383a7927f99cc532cb9'
        '7.0.0' = '4d5b3b264a003e17fa7b4f0f44372596a48322e52c8432bc3cdc1463e22b18a3'
        '7.0.1' = '506df5ad5179020eb0539162f8c0cd381ff2e0fc9082f05b65005250b6443bae'
        '7.0.2' = 'f0f0fbab2094dc84b29d5a72959e8f2808493f5dbd93254a930598810edbf495'
        '7.1.0' = 'a607c369173e2f120197b58dd604cc11561b47828b3c4d44fb7e8fbd95212aa0'
    }
    $previousExe = @{
        '6.0.0' = '0bc5fc055052833269ceb4d6620f98b14d23d5f880dcdb7eae31c4c0290b8535'
        '7.0.0' = '0586156eeacf903914056ec9841381fd41f5c637cc90c97f70f1bf026eca000a'
        '7.0.1' = '5e1988f9fc73ab3159b451c8324acc19face2c2234f636d3301f874372498f25'
        '7.0.2' = '29d43402034d8e5b89b22105cbc6d9561ae7831ffb91d14c386c910053cfabe8'
        '7.1.0' = '017af731a1c432b7715c6ec4f79ea05e7291495946a92f4f22e304f076e3f9c1'
    }

    # Test each stable predecessor directly. Only the first stable installer
    # takes its Studio fixture from the preview channel.
    $required = [ordered]@{
        '1.0.0' = '0.8.6'; '1.0.1' = '1.0.0'; '1.0.2' = '1.0.1'; '1.0.3' = '1.0.2'
        '1.0.4' = '1.0.3'; '1.0.5' = '1.0.4'
    }
    $targets = if ($Target -ceq '1.0.0' -or !$required.Contains($Target)) {
        $Target
    } else {
        $required.Keys | Where-Object { $_ -cne '1.0.0' -and [version]$_ -le [version]$Target }
    }
    foreach ($release in $targets) {
        $studioJson = node (Join-Path $PSScriptRoot 'previous_studio.mjs') $release
        if ($LASTEXITCODE) { throw 'Cannot authenticate the previous Studio installer.' }
        $studioSource = $studioJson | ConvertFrom-Json
        $expected = $required[$release]
        if ($expected -and (!$studioSource -or $studioSource.version -cne $expected)) {
            throw "Silune $Target must be tested over the signed $expected MSI and executable."
        }
        if ($studioSource) {
            $previous.Add($studioSource.version, $studioSource.msi)
            $previousExe.Add($studioSource.version, $studioSource.exe)
        }
    }

    $targetBuild = [version](Get-SiluneWindowsVersion $Target)
    $cases = foreach ($entry in $previous.GetEnumerator()) {
        $version = $entry.Key
        $build = [version](Get-SiluneWindowsVersion $version)
        if ($build -ge $targetBuild) { throw "Expected an upgrade from $version to $Target" }
        $app = if ($build.Major -ge 6) { 'Silune' } else { 'pupue' }
        $base = Get-SiluneDownloadBase $version
        $tag = $base.Split('/')[-1]
        if ($FromTag -and $tag -cne $FromTag) { continue }
        if ($entry.Value -cnotmatch '\A[a-f0-9]{64}\z' -or
            ($app -ceq 'Silune' -and $previousExe[$version] -cnotmatch '\A[a-f0-9]{64}\z')) {
            throw "Missing or malformed upgrade fixture digest for $version."
        }
        [pscustomobject]@{
            Tag = $tag
            Version = $version
            App = $app
            Url = "$base/$app-$version-windows-x64.msi"
            MsiSha256 = $entry.Value
            ExeSha256 = $previousExe[$version]
        }
    }
    if (!$cases -or ($FromTag -and @($cases).Count -ne 1)) { throw 'Unknown or ambiguous MSI upgrade source.' }
    return $cases
}
