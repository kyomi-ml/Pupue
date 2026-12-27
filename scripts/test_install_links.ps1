# Validate local Markdown/HTML references in the user-facing guides on disk.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Directory)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath($Directory).TrimEnd('\') + '\'
$count = 0
foreach ($name in @('README.md', 'README.en.md', 'docs\SILUNE-6.md', 'docs\GUIDE.ru.md',
                     'docs\DESKTOP.md', 'docs\LAB.md', 'SUPPORT.md', 'SECURITY.md')) {
    $file = Join-Path $root $name
    $body = [IO.File]::ReadAllText($file) -replace '(?s)```.*?```', ''
    foreach ($match in [regex]::Matches($body, '(?:\]\(<?([^\s)>]+)>?\)|(?:src|href)="([^"]+)")')) {
        $relative = ($match.Groups[1].Value + $match.Groups[2].Value).Split('#')[0]
        if (-not $relative -or $relative -match '^[A-Za-z]+:') { continue }
        $target = [IO.Path]::GetFullPath([IO.Path]::Combine([IO.Path]::GetDirectoryName($file), [Uri]::UnescapeDataString($relative)))
        if (-not $target.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) -or
            -not [IO.File]::Exists($target)) { throw "Missing or out-of-package link in $name -> $relative" }
        $count++
    }
}
if ($count -eq 0) { throw 'No documentation links were checked.' }
Write-Host "PASS $count local documentation links"
