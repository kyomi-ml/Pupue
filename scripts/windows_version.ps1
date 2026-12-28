# Windows Installer and PE FileVersion advance independently of the archive
# aliases. Only known Studio product lines are accepted for new packages.
function Get-SiluneWindowsVersion([string]$Version) {
    if ($Version -cnotmatch '\A(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\z') { throw 'Malformed product version.' }
    $line = "$($Matches[1]).$($Matches[2])"
    $patch = [uint16]$Matches[3]
    $map = ConvertFrom-StringData -StringData (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../packaging/version-map.txt'))
    if ($map.ContainsKey($line)) { return "$($map[$line]).$patch" }
    if ($Version -match '^[3-7]\.') { return $Version }
    throw "Unknown product generation $line."
}

function Test-SiluneStudioVersion([string]$Version) {
    return (Get-SiluneWindowsVersion $Version) -cne $Version
}

function Assert-SiluneVersionMetadata([object]$Manifest, [string]$Version) {
    $expected = Get-SiluneWindowsVersion $Version
    if ($Manifest.version -cne $Version) { throw 'Wrong signed product version.' }
    if ($expected -ceq $Version) { return }
    $channel = if ($Version.StartsWith('0.')) { 'preview' } else { 'stable' }
    if ($Manifest.schema_version -ne 3 -or $Manifest.windows_version -cne $expected -or
        $Manifest.release_channel -cne $channel) { throw 'Unexpected Studio release metadata.' }
}
