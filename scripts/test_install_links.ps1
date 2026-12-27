# Validate local Markdown/HTML references in the user-facing guides on disk.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Directory)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'install_files.ps1')
$root = [IO.Path]::GetFullPath($Directory).TrimEnd('\') + '\'
$documents = @($PupueDocs | Where-Object { $_ -like '*.md' })
# Check the actual package against the allowlist. Losing a document with no
# inbound links or adding unrelated development notes must fail the build.
$onDisk = @(Get-ChildItem -LiteralPath $root -File -Filter '*.md' -Recurse -Force |
    ForEach-Object { $_.FullName.Substring($root.Length) })
$diff = @(Compare-Object -ReferenceObject $documents -DifferenceObject $onDisk)
if ($diff.Count) { throw "Unexpected or missing package documents: $($diff.InputObject -join ', ')" }
$media = @($PupueDocs | Where-Object { $_ -match '^(assets|media)\\' })
$actual = @(Get-ChildItem -LiteralPath (Join-Path $root 'assets'),(Join-Path $root 'media') -File -Recurse -Force |
    ForEach-Object { $_.FullName.Substring($root.Length) })
$diff = @(Compare-Object -ReferenceObject $media -DifferenceObject $actual -CaseSensitive)
if ($diff.Count) { throw "Unexpected or missing package media: $($diff.InputObject -join ', ')" }
$count = 0
foreach ($name in $onDisk) {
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
Write-Host "PASS $count local documentation links in $($onDisk.Count) documents"
