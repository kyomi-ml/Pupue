[CmdletBinding()]
param(
    [string]$OutputDir
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $OutputDir) { $OutputDir = Join-Path $root 'dist' }
$dist = Join-Path $root 'dist'
$exe = Join-Path $dist 'Silune.exe'
$manifestPath = Join-Path $dist 'pupue.release.json'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Build and package first: $exe is missing." }
if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw "Release manifest missing: $manifestPath" }

$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
$version = [string]$manifest.version
if ($version -notmatch '\A\d+\.\d+\.\d+\z') { throw 'Invalid release manifest version.' }

function Remove-SiluneZipWorkspace {
    param([string]$Path)
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if (-not $item) { return }
    $temp = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
    if (-not $item.PSIsContainer -or $item.Parent.FullName.TrimEnd('\') -ine $temp -or
        $item.Name -cnotmatch '^silune-portable-(check-)?[a-f0-9]{32}$' -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected portable staging directory.'
    }
    Remove-Item -LiteralPath $item.FullName -Recurse -Force
}

$stage = Join-Path $env:TEMP ('silune-portable-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage -Force | Out-Null
try {
    # Keep the documentation and notices identical to the MSI and to the
    # installed ZIP. A recursive docs copy would include internal archives.
    . (Join-Path $PSScriptRoot 'install_files.ps1')
    $fromRoot = $PupueDocs + @('assets\app.png', 'assets\app.ico', 'assets\branding\banner.png')
    foreach ($name in ($PupueBinaries + $fromRoot)) {
        $src = if ($PupueBinaries -contains $name) { Join-Path $dist $name } else { Join-Path $root $name }
        if (-not (Test-PupueRegularFile $src)) { throw "Portable payload missing or linked: $name" }
        $dst = Join-Path $stage $name
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $dst))
        Copy-Item -LiteralPath $src -Destination $dst
    }

    # The archived guide uses PNGs. Its old GIF and film do not belong in Silune 6.
    $screens = New-Item -ItemType Directory -Path (Join-Path $stage 'assets\screenshots')
    Get-ChildItem -LiteralPath (Join-Path $root 'assets\screenshots') -File -Filter '*.png' |
        ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $screens.FullName }

    # Keep both the root install.cmd entry and the scripts/ mirror.
    $installScripts = @('install.ps1', 'install.cmd') + $PupueScripts
    $scripts = New-Item -ItemType Directory -Path (Join-Path $stage 'scripts')
    foreach ($name in $installScripts) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $stage
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $scripts.FullName
    }

    if (-not (Test-Path -LiteralPath $OutputDir)) { New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null }
    $zip = Join-Path ([IO.Path]::GetFullPath($OutputDir)) ("Silune-$version-windows-x64.zip")
    if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal

    & (Join-Path $PSScriptRoot 'write_sha256.ps1') -Path $zip
    if (-not (Test-Path -LiteralPath ($zip + '.sha256') -PathType Leaf)) { throw 'Portable archive .sha256 was not written.' }

    # Verify extraction, the required payload and that the archive carries the exact release exe.
    $check = Join-Path $env:TEMP ('silune-portable-check-' + [guid]::NewGuid().ToString('N'))
    try {
        Expand-Archive -LiteralPath $zip -DestinationPath $check -Force
        foreach ($name in ($PupueBinaries + $fromRoot + $installScripts)) {
            if (-not (Test-Path -LiteralPath (Join-Path $check $name) -PathType Leaf)) { throw "Portable archive is missing $name" }
        }
        $insideHash = (Get-FileHash -LiteralPath (Join-Path $check 'Silune.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
        $exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($insideHash -ne $exeHash) { throw 'Portable archive exe hash mismatch.' }
        # Exercise the actual allowlist and inventory without shell integration.
        & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $check
        & {
            $installed = Join-Path $check 'isolated-install'
            Install-PupueFiles -Directory $installed -Source $check -Scripts $check
            & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $installed
            Remove-PupueFiles -Directory $installed
            if ([IO.Directory]::Exists($installed)) { throw 'ZIP install left files after removal.' }
        }
    } finally {
        Remove-SiluneZipWorkspace $check
    }
    Write-Host "Portable archive: $zip"
    Write-Host "SHA-256: $((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant())"
} finally {
    Remove-SiluneZipWorkspace $stage
}
