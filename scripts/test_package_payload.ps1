# No installers, network, real profiles or credentials. Run in Windows PowerShell.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'package_checks.ps1')
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$root = Join-Path $temp ('silune-package-test-' + [guid]::NewGuid().ToString('N'))
$dist = Join-Path $root 'dist'
[void][IO.Directory]::CreateDirectory($dist)
try {
    $sources = $PupueDocs + @('assets\screenshots\private.png', 'assets\screenshots\old.gif', 'docs\internal.md')
    $sources += @($SiluneInstallerFiles | ForEach-Object { "scripts\$_" })
    $sources += @($PupueBinaries | ForEach-Object { "dist\$_" })
    foreach ($name in $sources) {
        $file = Join-Path $root $name
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($file))
        [IO.File]::WriteAllText($file, $name)
    }
    foreach ($qa in $true, $false) {
        $msi = Get-SilunePackageFiles -Root $root -Dist $dist -QA:$qa
        $zip = Get-SilunePackageFiles -Root $root -Dist $dist -QA:$qa -Zip
        foreach ($map in $msi, $zip) {
            if ($map.Keys -match 'private|old\.gif|internal' -or
                @($map.Keys -match '^assets/screenshots/').Count -ne 3 -or
                !$map.ContainsKey('docs/STUDIO-1.0.3.md') -or
                !$map.ContainsKey('docs/STUDIO-1.0.4.md') -or
                !$map.ContainsKey('docs/STUDIO-1.0.5.md') -or
                $map.ContainsKey('scripts/install.ps1') -eq $qa -or
                $map.ContainsKey('pupue.release.json') -eq $qa -or
                $map.ContainsKey('pupue.sbom.json') -eq $qa) { throw 'Unsafe or incorrect package payload.' }
        }
        $delta = @(Compare-Object @($msi.Keys) @($zip.Keys) -CaseSensitive)
        if ($qa -and $delta.Count) { throw 'QA package contents should match.' }
        if (!$qa -and ($delta.Count -ne $SiluneInstallerFiles.Count -or
            (Compare-Object $delta.InputObject $SiluneInstallerFiles -CaseSensitive))) { throw 'Incorrect ZIP installer mirror.' }
        Write-SilunePackageZip (Join-Path $root "test-$qa.zip") $zip
    }
    [IO.File]::Delete((Join-Path $root 'assets\screenshots\capture.png'))
    $refused = $false
    try { Get-SilunePackageFiles -Root $root -Dist $dist -QA | Out-Null }
    catch { if ($_.Exception.Message -notlike '*capture.png*') { throw }; $refused = $true }
    if (!$refused) { throw 'A required screenshot was optional.' }
    Write-Host 'PASS QA and release file lists, ZIP hashes, stray image exclusion and missing asset refusal'
} finally {
    $path = Get-Item -LiteralPath $root -Force
    if ($path.Parent.FullName -ine $temp -or $path.Name -cnotmatch '^silune-package-test-[a-f0-9]{32}$' -or
        ($path.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected test directory.' }
    Remove-Item -LiteralPath $path.FullName -Recurse -Force
}
