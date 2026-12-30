# Compare the current QA installer with an unpublished patch build.
# This runs only on a fresh hosted machine, after the current MSI smoke test.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$MsiPath)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows') {
    throw 'The forward upgrade needs a disposable Windows runner.'
}
. (Join-Path $PSScriptRoot 'msi_upgrade_sources.ps1')
$product = Get-SiluneUpgradeTarget
$parts = [version]$product
$nextProduct = "$($parts.Major).$($parts.Minor).$($parts.Build + 1)"
$currentBuild = "$(Get-SiluneWindowsVersion $product).0"
$nextBuild = "$(Get-SiluneWindowsVersion $nextProduct).0"
$PSNativeCommandUseErrorActionPreference = $true
$current = (Resolve-Path -LiteralPath $MsiPath).Path
$work = Join-Path $env:RUNNER_TEMP ('silune-next-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $work 'source'
$profilePath = Join-Path $work 'profile'
$first = Join-Path $work 'original location'
$next = Join-Path $work 'updated location'
[void][IO.Directory]::CreateDirectory($work)
[void][IO.Directory]::CreateDirectory($profilePath)
$archive = Join-Path $work 'next.zip'
git archive HEAD --format=zip --output=$archive
[IO.Compression.ZipFile]::ExtractToDirectory($archive,$source)
foreach ($file in 'Cargo.toml','Cargo.lock') {
    $path = Join-Path $source $file
    $before = [IO.File]::ReadAllText($path)
    $pattern = '(?m)^name = "pupue"\r?\nversion = "' + [regex]::Escape($product) + '"'
    if ([regex]::Matches($before,$pattern).Count -ne 1) { throw "Expected one Silune package in $file" }
    [IO.File]::WriteAllText($path, ($before -replace $pattern,('name = "pupue"' + [Environment]::NewLine + 'version = "' + $nextProduct + '"')))
}
$build = Join-Path $work 'build'
$dist = Join-Path $build 'release'
$expected = Join-Path $dist 'pupue.exe'
Push-Location $source
try {
    cargo build --locked --offline --release --bin pupue --target-dir $build --features desktop-only
    node scripts/check_distribution.mjs $expected
    ./scripts/build_msi.ps1 -DistDir $dist -QA
} finally { Pop-Location }
$future = (Resolve-Path -LiteralPath (Join-Path $dist "Silune-$nextProduct-QA-windows-x64.msi")).Path
function Invoke-InstallerTest([string]$Mode, [string]$Msi, [string]$Destination) {
    $arguments = @($Mode, ('"' + $Msi + '"'), '/qn', '/norestart')
    if ($Mode -eq '/i') { $arguments += ('INSTALLFOLDER="' + $Destination + '"') }
    $process = Start-Process -FilePath msiexec.exe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode) { throw "Upgrade MSI returned $($process.ExitCode)" }
}
$runPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$owner = 'HKCU:\Software\Kyomi-ml\Silune'
if ((Get-ItemProperty -LiteralPath $runPath -Name Silune -ErrorAction Ignore) -or
    (Get-ItemProperty -LiteralPath $owner -Name MsiInstallFolder -ErrorAction Ignore)) { throw 'Expected a clean runner.' }
$env:PUPUE_DATA_DIR = $profilePath
$installed = $null
$original = Join-Path $first 'Silune.exe'
$newExe = Join-Path $next 'Silune.exe'
try {
    Invoke-InstallerTest '/i' $current $first
    $installed = $current
    if ((Get-Item -LiteralPath $original).VersionInfo.FileVersion -cne $currentBuild) { throw "Expected $product" }
    $originalHash = (Get-FileHash -LiteralPath $original).Hash
    $process = Start-Process -FilePath $original -ArgumentList '--selftest' -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode) { throw 'Current selftest failed' }
    $profileFile = Join-Path $profilePath 'config.json'
    $profileHash = (Get-FileHash -LiteralPath $profileFile).Hash
    $original = Join-Path (Get-ItemPropertyValue -LiteralPath $owner -Name MsiInstallFolder) 'Silune.exe'
    if (!(Test-Path -LiteralPath $runPath)) { [void](New-Item -Path $runPath) }
    New-ItemProperty -LiteralPath $runPath -Name Silune -PropertyType String -Value ('"'+$original+'"') | Out-Null
    Invoke-InstallerTest '/i' $future $next
    $installed = $future
    if ((Test-Path -LiteralPath $original) -or (Get-Item -LiteralPath $newExe).VersionInfo.FileVersion -cne $nextBuild) {
        throw 'Upgrade did not replace the previous executable with the fixture build.'
    }
    $newHash = (Get-FileHash -LiteralPath $newExe).Hash
    if ($newHash -eq $originalHash -or $newHash -ne (Get-FileHash -LiteralPath $expected).Hash) { throw 'Wrong EXE after upgrade.' }
    $active = Join-Path (Get-ItemPropertyValue -LiteralPath $owner -Name MsiInstallFolder) 'Silune.exe'
    if ($active -ine $newExe -or (Get-ItemPropertyValue -LiteralPath $runPath -Name Silune) -ine ('"'+$newExe+'"')) {
        throw 'Startup command or installation ownership did not follow the relocated EXE.'
    }
    if ((Get-FileHash -LiteralPath $profileFile).Hash -ne $profileHash) { throw 'Updated profile changed before launch.' }
    $process = Start-Process -FilePath $newExe -ArgumentList '--selftest' -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -or $profileHash -ne (Get-FileHash -LiteralPath $profileFile).Hash) { throw 'Updated profile mismatch.' }
    Invoke-InstallerTest '/x' $future ''
    $installed = $null
    if ((Get-ItemProperty -LiteralPath $runPath -Name Silune -ErrorAction Ignore) -or (Test-Path -LiteralPath $newExe) -or
        $profileHash -ne (Get-FileHash -LiteralPath $profileFile).Hash) { throw 'Uninstall did not preserve the profile or clear owned startup.' }
    Write-Host "PASS $product to isolated $nextProduct, relocated EXE, opt-in and profile retention"
} finally {
    if ($installed) { Invoke-InstallerTest '/x' $installed '' }
}
