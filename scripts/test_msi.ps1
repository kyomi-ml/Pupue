[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$MsiPath
)

Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'install_files.ps1')
$ErrorActionPreference = 'Stop'
$resolved = (Resolve-Path -LiteralPath $MsiPath).Path
if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) { throw "MSI not found: $resolved" }
$shaFile = $resolved + '.sha256'
if (Test-Path -LiteralPath $shaFile -PathType Leaf) {
    $expected = ((Get-Content -LiteralPath $shaFile -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -LiteralPath $resolved -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expected -ne $actual) { throw 'MSI SHA-256 does not match its sidecar.' }
}

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Run this MSI smoke test on a disposable GitHub-hosted Windows runner only.'
}
$install = Join-Path $env:RUNNER_TEMP ('pupue-msi-smoke-' + [guid]::NewGuid().ToString('N'))
$programs = [Environment]::GetFolderPath('Programs')
$startMenuLink = Join-Path $programs 'Silune\Silune.lnk'
$studioLink = Join-Path $programs 'Silune\Silune Studio.lnk'
if (Test-Path -LiteralPath $studioLink) { throw 'Refusing to overwrite an existing Studio shortcut.' }
if (Test-Path -LiteralPath $startMenuLink) { throw "Refusing to test: Start Menu shortcut already exists at $startMenuLink" }
$dataMarker = Join-Path $env:LOCALAPPDATA 'Pupue\config.json'
$dataBefore = Test-Path -LiteralPath $dataMarker
$versionOut = Join-Path $env:TEMP ('pupue-msi-version-' + [guid]::NewGuid().ToString('N') + '.txt')
$installed = $false

try {
    $installArgs = @('/i', ('"' + $resolved + '"'), '/qn', '/norestart', ('INSTALLFOLDER="' + $install + '"'))
    # Test the selected folder, including an unregistered ZIP installation.
    [void][IO.Directory]::CreateDirectory($install)
    $receipt = Join-Path $install '.pupue-install.json'
    [IO.File]::WriteAllText($receipt, 'fixture')
    $blocked = Start-Process msiexec.exe -ArgumentList $installArgs -PassThru -Wait -WindowStyle Hidden
    $installed = $blocked.ExitCode -eq 0
    if ($blocked.ExitCode -ne 1603 -or [IO.File]::ReadAllText($receipt) -ne 'fixture' -or
        (Test-Path -LiteralPath (Join-Path $install 'Silune.exe')) -or (Test-Path -LiteralPath $startMenuLink)) {
        throw "MSI did not refuse the ZIP installation cleanly (exit $($blocked.ExitCode))."
    }
    [IO.File]::Delete($receipt)
    [IO.Directory]::Delete($install, $false)
    $installProcess = Start-Process msiexec.exe -ArgumentList $installArgs -PassThru -Wait -WindowStyle Hidden
    if ($installProcess.ExitCode -ne 0) { throw "msiexec install failed with exit code $($installProcess.ExitCode)." }
    $installed = $true
    & (Join-Path $PSScriptRoot 'test_install_links.ps1') -Directory $install
    & {
        try { Assert-SiluneZipOwner -Directory $install }
        catch {
            if ($_.Exception.Message -like '*MSI installation owns*') { return }
            throw
        }
        throw 'ZIP did not detect the MSI owner.'
    }

    foreach ($relative in @('Silune.exe', 'README.md', 'LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md', 'THIRD_PARTY_NOTICES.md', 'docs\engineering\ARCHITECTURE.md', 'assets\screenshots\board-status.png')) {
        if (-not (Test-Path -LiteralPath (Join-Path $install $relative) -PathType Leaf)) { throw "MSI payload is missing $relative" }
    }
    if (-not (Test-Path -LiteralPath $startMenuLink -PathType Leaf)) { throw 'Start Menu shortcut was not created.' }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($startMenuLink)
    $exe = Join-Path $install 'Silune.exe'
    if (-not (Test-Path -LiteralPath $shortcut.TargetPath -PathType Leaf)) { throw "Start Menu shortcut target is missing: $($shortcut.TargetPath)" }
    # Windows may store the shortcut target with the long 8.3 spelling while $install uses the short spelling (RUNNER~1); compare the actual file instead of raw path text.
    $shortcutHash = (Get-FileHash -LiteralPath $shortcut.TargetPath -Algorithm SHA256).Hash
    $exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    if ($shortcutHash -ne $exeHash) { throw "Start Menu shortcut targets a different file: $($shortcut.TargetPath)" }
    if (!(Test-Path -LiteralPath $studioLink -PathType Leaf)) { throw 'No Silune Studio shortcut.' }
    $studio = $shell.CreateShortcut($studioLink)
    if ($studio.Arguments -cne '--studio' -or (Get-FileHash -LiteralPath $studio.TargetPath).Hash -ne $exeHash) {
        throw 'Studio shortcut must open the installed EXE without starting recording.'
    }
    & (Join-Path $PSScriptRoot 'test_studio_ui.ps1') -Exe $exe
    $v = Start-Process -FilePath $exe -ArgumentList '--version' -PassThru -Wait -RedirectStandardOutput $versionOut
    if ($v.ExitCode -ne 0) { throw "Installed Silune.exe --version failed with exit code $($v.ExitCode)" }
    if (((Get-Content -LiteralPath $versionOut -Raw).Trim()) -notmatch '^Silune\s+\d+\.\d+\.\d+') { throw 'Installed Silune.exe reported an unexpected version string.' }

    $uninstall = Start-Process msiexec.exe -ArgumentList @('/x', ('"' + $resolved + '"'), '/qn', '/norestart') -PassThru -Wait
    if ($uninstall.ExitCode -ne 0) { throw "msiexec uninstall failed with exit code $($uninstall.ExitCode)." }
    $installed = $false
    Start-Sleep -Seconds 1
    if (Test-Path -LiteralPath $install) { throw 'Install folder survived MSI uninstall.' }
    if (Test-Path -LiteralPath $startMenuLink) { throw 'Start Menu shortcut survived MSI uninstall.' }
    if (Test-Path -LiteralPath $studioLink) { throw 'Studio shortcut survived MSI uninstall.' }
    if (Get-SiluneRegistryValue -LiteralPath 'HKCU:\Software\Kyomi-ml\Silune' -Name MsiInstallFolder) {
        throw 'MSI ownership marker survived uninstall.'
    }
    if ((Test-Path -LiteralPath $dataMarker) -ne $dataBefore) { throw 'MSI uninstall changed user data unexpectedly.' }
    Write-Host 'MSI smoke test: install, payload, shortcut, version and uninstall OK.'
} finally {
    if ($installed) {
        $cleanup = Start-Process msiexec.exe -ArgumentList @('/x', ('"' + $resolved + '"'), '/qn', '/norestart') -PassThru -Wait -ErrorAction SilentlyContinue
        if ($cleanup) { Start-Sleep -Seconds 1 }
    }
    if (Test-Path -LiteralPath $install) { Remove-Item -LiteralPath $install -Recurse -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $versionOut -Force -ErrorAction SilentlyContinue
}
