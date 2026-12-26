# Run only on a fresh Windows-hosted CI worker, after the clean MSI smoke test.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$MsiPath)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The upgrade test requires a disposable GitHub-hosted runner.'
}
$new=(Resolve-Path -LiteralPath $MsiPath).Path
$work=Join-Path $env:RUNNER_TEMP ('pupue-upgrade-'+[guid]::NewGuid().ToString('N'))
$old=Join-Path $work 'previous.msi'
$install=Join-Path $work 'bin'
$exe=Join-Path $install 'pupue.exe'
$data=Join-Path $work 'profile'
$config=Join-Path $data 'config.json'
New-Item -ItemType Directory -Path $work,$data | Out-Null
Invoke-WebRequest -Uri 'https://github.com/kyomi-ml/Pupue/releases/download/v4.0.0/pupue-4.0.0-windows-x64.msi' -OutFile $old -MaximumRetryCount 3
if ((Get-FileHash -LiteralPath $old).Hash -ne 'dde123b7a60e7ee3c43db03ba3fc85a49ff6261000e7a842cb703c1a7339529c') {
    throw 'Unexpected previous MSI. Aborting before install.'
}
function Invoke-PupueInstaller([string]$Mode,[string]$File){
    $params=@($Mode,('"' + $File + '"'),'/qn','/norestart')
    if ($Mode -eq '/i') { $params+=('INSTALLFOLDER="'+$install+'"') }
    $p=Start-Process msiexec.exe -ArgumentList $params -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Windows Installer failed $Mode $File ($($p.ExitCode))" }
}
function Test-PupueStart([int]$Major) {
    if ((Get-Item -LiteralPath $exe).VersionInfo.ProductMajorPart -ne $Major) { throw "Expected installed major version $Major" }
    $p=Start-Process $exe -ArgumentList '--selftest' -WorkingDirectory $install -NoNewWindow -PassThru -Wait
    if ($p.ExitCode -ne 0) { throw "Offline startup failed on $Major ($($p.ExitCode))" }
}
$env:PUPUE_DATA_DIR=$data
Invoke-PupueInstaller /i $old
Test-PupueStart 4
$backup=Join-Path $work 'backup'
Copy-Item -LiteralPath $data -Destination $backup -Recurse
$prior=(Get-FileHash -LiteralPath $config).Hash
Invoke-PupueInstaller /i $new
if ((Get-FileHash -LiteralPath $config).Hash -ne $prior) { throw 'Upgrade replaced profile' }
Test-PupueStart 5
Test-PupueStart 5
if ((Get-FileHash -LiteralPath $config).Hash -ne $prior) { throw 'Startup rewrote existing settings' }
Invoke-PupueInstaller /x $new
if ((Test-Path -LiteralPath $exe) -or !(Test-Path -LiteralPath $config)) { throw 'Uninstall changed profile or left the executable' }
$env:PUPUE_DATA_DIR=$backup
Invoke-PupueInstaller /i $old
Test-PupueStart 4
if ((Get-FileHash -LiteralPath (Join-Path $backup 'config.json')).Hash -ne $prior) { throw 'Rollback profile mismatch' }
Invoke-PupueInstaller /x $old
Write-Host 'MSI upgrade 4 -> 5, restart, removal and rollback to 4 with backup OK.'
