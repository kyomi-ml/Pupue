# Run after the clean MSI smoke test. Never install on a developer machine.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$MsiPath)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The upgrade test requires a disposable GitHub-hosted runner.'
}

$current = (Resolve-Path -LiteralPath $MsiPath).Path
$cargo = Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\Cargo.toml') -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$target = $Matches[1]
$installer = New-Object -ComObject WindowsInstaller.Installer
$previous = [ordered]@{
    '4.0.0' = 'dde123b7a60e7ee3c43db03ba3fc85a49ff6261000e7a842cb703c1a7339529c'
    '5.0.0' = '2f49bda9e9c2f593384a6f89589bb98b4052a8fbbfea3828b9efecee18e441cd'
    '6.0.0' = 'bde099f0f9c6632b7d38e39c1c791c38a1495dda53d26383a7927f99cc532cb9'
}
$published6Exe = '0bc5fc055052833269ceb4d6620f98b14d23d5f880dcdb7eae31c4c0290b8535'

function Get-PupueProductCode([string]$File, [string]$Expected) {
    $database = $installer.OpenDatabase($File, 0)
    $view = $database.OpenView('SELECT Property, Value FROM Property')
    $properties = @{}
    try {
        [void]$view.Execute()
        while ($record = $view.Fetch()) {
            $properties[$record.StringData(1)] = $record.StringData(2)
        }
    } finally {
        [void]$view.Close()
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($view)
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($database)
    }
    if ($properties.ProductVersion -ne $Expected -or
        $properties.UpgradeCode -ne '{B97E52BE-1CD1-4628-B15D-E2CC99918075}') {
        throw "Unexpected release family or MSI version for $Expected"
    }
    return $properties.ProductCode
}

function Invoke-PupueInstaller([string]$Mode, [string]$File) {
    $params = @($Mode, ('"' + $File + '"'), '/qn', '/norestart')
    if ($Mode -eq '/i' -and -not $sameName) { $params += ('INSTALLFOLDER="' + $install + '"') }
    $p = Start-Process -FilePath msiexec.exe -ArgumentList $params -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Windows Installer failed $Mode $File ($($p.ExitCode))" }
}

function Test-PupueStart([string]$Expected) {
    $v = (Get-Item -LiteralPath $exe).VersionInfo
    $actual = "$($v.ProductMajorPart).$($v.ProductMinorPart).$($v.ProductBuildPart)"
    if ($actual -ne $Expected) { throw "Expected installed $Expected, found $actual" }
    if ($Expected -eq '6.0.0' -and (Get-FileHash -LiteralPath $exe).Hash -ne $published6Exe) {
        throw 'Installed 6.0.0 does not match the reviewed public executable.'
    }
    $p = Start-Process -FilePath $exe -ArgumentList '--selftest' -WorkingDirectory $install -WindowStyle Hidden -PassThru
    if (-not $p.WaitForExit(60000)) {
        $p.Kill()
        throw "Offline startup timed out on $Expected"
    }
    if ($p.ExitCode -ne 0) { throw "Offline startup failed on $Expected ($($p.ExitCode))" }
}

function Write-SiluneUpgradeFixture([string]$Folder, [bool]$IncludeWorkspace) {
    $files = [ordered]@{
        'silune-ui.json' = '{"still":true,"opaque":true,"scale":90,"pauseWave":true}'
        'silune-window.json' = '{"rect":[40,40,928,616],"dpi":96}'
    }
    if ($IncludeWorkspace) {
        # A current user's data includes local files outside config.json.
        $files['silune-ui.json'] = '{"still":true,"opaque":true,"scale":90,"pauseWave":true,"compactSize":"mini","soundVolume":32,"lang":"auto","onboarded":true}'
        $files['silune-library.json'] = '[{"name":"Sample","starred":true,"tags":"desktop"}]'
        $files['silune-draft.json'] = '{"base":{"monitor":1},"edits":{"monitor":2}}'
        $files['lab-reports.json'] = '[{"created":1500,"duration":1000,"moves":2,"tied":0,"gaps":0,"hz":1000,"intervals":[1,1,1,1],"bins":[1,0,0,0,0,0,0],"buttons":[[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0]],"wheel":[0,0,0,0],"trace":[[5,0,0],[6,1000,920]]}]'
    }
    foreach ($entry in $files.GetEnumerator()) {
        [IO.File]::WriteAllText((Join-Path $Folder $entry.Key), $entry.Value)
    }
    return @('config.json') + @($files.Keys)
}

function Test-PupueProfile([string]$Folder, [string]$Step) {
    foreach ($name in $hashes.Keys) {
        $file = Join-Path $Folder $name
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $hashes[$name]) {
            throw "$Step changed $name"
        }
    }
}

function Test-PupueUpgrade([string]$Version, [string]$ExpectedHash) {
    if ([version]$Version -ge [version]$target) { throw "Expected an upgrade from $Version to $target" }
    $work = Join-Path $env:RUNNER_TEMP ('silune-upgrade-' + [guid]::NewGuid().ToString('N'))
    $old = Join-Path $work 'previous.msi'
    $sameName = ([version]$Version).Major -ge 6
    $previousName = if ($sameName) { 'Silune' } else { 'pupue' }
    # Test the normal per-user path as well as a forced, isolated legacy path.
    $install = if ($sameName) { Join-Path $env:LOCALAPPDATA 'Programs\Silune' } else { Join-Path $work 'bin' }
    if (Test-Path -LiteralPath $install) { throw 'Refusing to overwrite an existing application folder.' }
    $exe = Join-Path $install "$previousName.exe"
    $data = Join-Path $work 'profile'
    $backup = Join-Path $work 'rollback'
    New-Item -ItemType Directory -Path $work,$data,$backup | Out-Null
    $url = "https://github.com/kyomi-ml/Silune/releases/download/v$Version/$previousName-$Version-windows-x64.msi"
    Invoke-WebRequest -Uri $url -OutFile $old -MaximumRetryCount 3
    if ((Get-FileHash -LiteralPath $old -Algorithm SHA256).Hash -ne $ExpectedHash) {
        throw "Unexpected previous MSI for $Version. Aborting before install."
    }
    $oldCode = Get-PupueProductCode $old $Version
    if ($installer.ProductState($oldCode) -eq 5 -or $installer.ProductState($newCode) -eq 5) {
        throw 'A version under test is already installed.'
    }
    $installed = $null
    $originalData = $env:PUPUE_DATA_DIR
    try {
        $env:PUPUE_DATA_DIR = $data
        Invoke-PupueInstaller /i $old
        $installed = $old
        Test-PupueStart $Version
        $fixture = Write-SiluneUpgradeFixture $data $sameName
        $hashes = @{}
        foreach ($name in $fixture) {
            $file = Join-Path $data $name
            $hashes[$name] = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
            Copy-Item -LiteralPath $file -Destination $backup
        }
        Test-PupueProfile $backup 'Rollback copy'
        Invoke-PupueInstaller /i $current
        $installed = $current
        # INSTALLSTATE_DEFAULT (5) means a product is installed for this user.
        if ($installer.ProductState($oldCode) -eq 5 -or $installer.ProductState($newCode) -ne 5) {
            throw 'Windows Installer did not replace the previous product'
        }
        if (Test-Path -LiteralPath (Join-Path $install 'pupue.exe')) { throw 'Legacy executable survived upgrade' }
        $exe = Join-Path $install 'Silune.exe'
        if ($sameName -and (Get-FileHash -LiteralPath $exe).Hash -eq $published6Exe) {
            throw 'The old Silune.exe was not replaced.'
        }
        Test-PupueProfile $data 'Upgrade'
        Test-PupueStart $target
        Test-PupueProfile $data 'First startup'
        Test-PupueStart $target
        Test-PupueProfile $data 'Restart'
        Invoke-PupueInstaller /x $current
        $installed = $null
        if (Test-Path -LiteralPath $exe) { throw 'Executable survived uninstall' }
        Test-PupueProfile $data 'Uninstall'

        $exe = Join-Path $install "$previousName.exe"
        $env:PUPUE_DATA_DIR = $backup
        Invoke-PupueInstaller /i $old
        $installed = $old
        Test-PupueStart $Version
        Test-PupueProfile $backup 'Rollback'
        Invoke-PupueInstaller /x $old
        $installed = $null
        Test-PupueProfile $backup 'Rollback uninstall'
        Test-PupueProfile $data 'Original data after rollback'
        Write-Host "MSI $Version -> $target -> $Version, restart, removal and profile retention OK."
    } finally {
        $env:PUPUE_DATA_DIR = $originalData
        if ($installed) { Invoke-PupueInstaller /x $installed }
    }
}

$newCode = Get-PupueProductCode $current $target
foreach ($entry in $previous.GetEnumerator()) {
    Test-PupueUpgrade $entry.Key $entry.Value
}
