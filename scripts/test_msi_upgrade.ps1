# Run on a fresh hosted runner, or after the release MSI smoke test.
[CmdletBinding(DefaultParameterSetName='All')]
param(
    [Parameter(Mandatory, ParameterSetName='All')]
    [Parameter(Mandatory, ParameterSetName='Single')][string]$MsiPath,
    [Parameter(Mandatory, ParameterSetName='Single')][ValidateNotNullOrEmpty()][string]$FromTag,
    [Parameter(Mandatory, ParameterSetName='Single')][ValidatePattern('\A[a-f0-9]{64}\z')][string]$MsiSha256,
    [Parameter(Mandatory, ParameterSetName='Single')][ValidatePattern('\A[a-f0-9]{64}\z')][string]$ExeSha256
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows') {
    throw 'The upgrade test requires a disposable GitHub-hosted Windows runner.'
}
. (Join-Path $PSScriptRoot 'install_files.ps1')
. (Join-Path $PSScriptRoot 'msi_upgrade_sources.ps1')

$current = (Resolve-Path -LiteralPath $MsiPath).Path
$target = Get-SiluneUpgradeTarget
$sources = @(Get-SiluneUpgradeSources -Target $target -FromTag $FromTag)
if ($PSCmdlet.ParameterSetName -eq 'All') {
    # Release mode tests all upgrades on the same runner before publication.
    # Read the checked local build, never a checksum from the installed app.
    $name = [IO.Path]::GetFileName($current)
    $line = (Get-Content -LiteralPath "$current.sha256" -Raw).Trim()
    if ($line -cnotmatch '\A([a-f0-9]{64})  (.+)\z' -or $Matches[2] -cne $name) {
        throw 'Missing or invalid candidate MSI checksum.'
    }
    $MsiSha256 = $Matches[1]
    $binary = if ($name -clike '*-QA-windows-x64.msi') { 'pupue.exe' } else { 'Silune.exe' }
    $ExeSha256 = (Get-FileHash -LiteralPath (Join-Path (Split-Path -Parent $current) $binary) -Algorithm SHA256).Hash
}
if ((Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash -ne $MsiSha256) {
    throw 'The MSI does not match the candidate that passed the clean installation test.'
}
$installer = New-Object -ComObject WindowsInstaller.Installer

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
    if ($properties.ProductVersion -ne (Get-SiluneWindowsVersion $Expected) -or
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

function Test-PupueStart([string]$Expected, [string]$ExpectedHash) {
    $v = (Get-Item -LiteralPath $exe).VersionInfo
    $actual = "$($v.ProductMajorPart).$($v.ProductMinorPart).$($v.ProductBuildPart)"
    if ($actual -ne $Expected) { throw "Expected installed $Expected, found $actual" }
    if ((Test-SiluneStudioVersion $Expected) -and $v.FileVersion -cne "$(Get-SiluneWindowsVersion $Expected).0") {
        throw 'Installer did not replace the old executable with the expected Windows build.'
    }
    if ($ExpectedHash -and (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $ExpectedHash) {
        throw "Installed $Expected does not match the reviewed executable."
    }
    $p = Start-Process -FilePath $exe -ArgumentList '--selftest' -WorkingDirectory $install -WindowStyle Hidden -PassThru
    if (-not $p.WaitForExit(60000)) {
        $p.Kill()
        throw "Offline startup timed out on $Expected"
    }
    if ($p.ExitCode -ne 0) { throw "Offline startup failed on $Expected ($($p.ExitCode))" }
}

function Write-SiluneUpgradeFixture([string]$Folder, [bool]$IncludeWorkspace, [bool]$LegacyDraft) {
    $files = [ordered]@{
        'silune-ui.json' = '{"still":true,"opaque":true,"scale":90,"pauseWave":true}'
        'silune-window.json' = '{"rect":[40,40,928,616],"dpi":96}'
    }
    if ($IncludeWorkspace) {
        # A current user's data includes local files outside config.json.
        $files['silune-ui.json'] = '{"still":true,"opaque":true,"scale":90,"pauseWave":true,"compactSize":"mini","soundVolume":32,"lang":"ru","onboarded":true}'
        $files['silune-library.json'] = '[{"name":"Desk","starred":true,"tags":"desktop","note":"first note"},{"name":"Travel","note":"second note"}]'
        $profile = Get-Content -LiteralPath (Join-Path $Folder 'config.json') -Raw | ConvertFrom-Json
        $fields = @('ui_compact','ui_shimmer','monitor','gate_button','toggle_key','zone','zone_width','zone_height',
            'zone_offset_x','zone_offset_y','ui_mini','ui_resources','ui_eco','ui_theme','ui_speed','ui_order','ui_color',
            'ui_stripe_width','ui_glow','ui_motion','ui_density','ui_intro','capture_fps')
        $presets = [ordered]@{ Desk = ($profile | Select-Object $fields); Travel = ($profile | Select-Object $fields) }
        $presets.Desk.capture_fps = 60
        $presets.Travel.capture_fps = 120
        $files['.config.json.profiles.json'] = $presets | ConvertTo-Json -Compress -Depth 4
        $files['silune-draft.json'] = if ($LegacyDraft) {
            '{"base":{"monitor":1,"aim_enabled":false,"aim_recoil_enabled":false},"edits":{"monitor":2,"aim_enabled":true,"aim_recoil_enabled":true}}'
        } else {
            '{"base":{"monitor":1},"edits":{"monitor":2}}'
        }
        $files['lab-reports.json'] = '[{"created":1500,"duration":1000,"moves":2,"tied":0,"gaps":0,"hz":1000,"intervals":[1,1,1,1],"bins":[1,0,0,0,0,0,0],"buttons":[[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0],[0,0,0,0]],"wheel":[0,0,0,0],"trace":[[5,0,0],[6,1000,920]]}]'
    }
    foreach ($entry in $files.GetEnumerator()) {
        [IO.File]::WriteAllText((Join-Path $Folder $entry.Key), $entry.Value)
    }
    return @('config.json') + @($files.Keys)
}

function Test-SilunePreviousOwner([string]$Work, [string]$InstalledExe) {
    $separate = Join-Path $Work 'separate ZIP'
    $zipSource = Join-Path $Work 'extracted ZIP'
    [void][IO.Directory]::CreateDirectory($zipSource)
    $zip = [IO.Path]::ChangeExtension($current, '.zip')
    if (Test-Path -LiteralPath $zip) {
        Expand-Archive -LiteralPath $zip -DestinationPath $zipSource
    } else {
        # Branch CI has no signing credentials. Ownership must be checked
        # before running the EXE or processing the signed payload.
        Copy-Item -LiteralPath $InstalledExe -Destination $zipSource
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'install.ps1'),(Join-Path $PSScriptRoot 'install_files.ps1') -Destination $zipSource
    }
    if (Get-SiluneRegistryValue -LiteralPath 'HKCU:\Software\Kyomi-ml\Silune' -Name MsiInstallFolder) {
        throw 'Expected the original marker-free MSI 6.0.0.'
    }
    $registration = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Silune'
    if (Test-Path -LiteralPath $registration) { throw 'Unexpected ZIP registration before the test.' }
    $blocked = $false
    try { & (Join-Path $zipSource 'install.ps1') -InstallDir $separate -NoLaunch -NoStartMenu }
    catch {
        if ($_.Exception.Message -notlike '*MSI installation owns*') { throw }
        $blocked = $true
    }
    if (!$blocked -or (Test-Path -LiteralPath $separate) -or (Test-Path -LiteralPath $registration)) {
        throw 'The ZIP installer attempted to take over registration from MSI 6.0.0.'
    }
    . (Join-Path $zipSource 'install_files.ps1')
    Assert-SiluneZipOwner $separate
    Write-Host 'MSI 6.0.0 owns registration and separate extraction remains available.'
}

function Test-SiluneCheckpoint([string]$Path, [string]$Previous) {
    $expected = @('Silune.settings.json','presets.json','silune-library.json','silune-draft.json','silune-ui.json','silune-window.json')
    foreach ($studioFile in 'capture-v1.json','clips-v1.sqlite3') {
        if (Test-Path -LiteralPath (Join-Path $Previous $studioFile)) { $expected += $studioFile }
    }
    $entries = @(Get-ChildItem -LiteralPath $Path -Force)
    if (Compare-Object ($expected + 'SHA256SUMS.txt') $entries.Name -CaseSensitive) { throw 'Unexpected checkpoint file set.' }
    $manifest = Join-Path $Path 'SHA256SUMS.txt'
    $seen = @{}
    foreach ($line in Get-Content -LiteralPath $manifest) {
        if ($line -cnotmatch '^([a-f0-9]{64})  (.+)$' -or $Matches[2] -cnotin $expected) {
            throw 'Invalid desktop checkpoint manifest.'
        }
        $seen.Add($Matches[2], $Matches[1])
    }
    foreach ($name in $expected) {
        if ((Get-FileHash -LiteralPath (Join-Path $Path $name)).Hash -ne $seen[$name]) { throw "Invalid checkpoint hash for $name" }
    }
    if ((Get-FileHash -LiteralPath (Join-Path $Previous '.config.json.profiles.json')).Hash -ne $seen['presets.json']) {
        throw 'The saved presets differ from the original profile.'
    }
    return (Get-FileHash -LiteralPath $manifest).Hash
}

function Assert-SiluneCurrentProfile($Settings) {
    if ($Settings.config_seal -cnotmatch '^v6:[a-f0-9]{64}$' -or
        ($Settings.PSObject.Properties.Name -match '^aim_') -or
        'auth_key' -in $Settings.PSObject.Properties.Name -or !$Settings.auth_key_protected) {
        throw 'Expected a protected v6 profile without retired fields.'
    }
}

function Test-SiluneProfileMigration([string]$FromVersion) {
    # Migrate a separate copy. Reading or rolling back the original profile
    # must still preserve the old seal and every original byte.
    $folder = Join-Path $work 'isolated profile migration'
    [void][IO.Directory]::CreateDirectory($folder)
    $copy = Join-Path $folder 'config.json'
    Copy-Item -LiteralPath (Join-Path $backup 'config.json') -Destination $copy
    $before = Get-Content -LiteralPath $copy -Raw | ConvertFrom-Json
    $oldSeal = if ($FromVersion -eq '4.0.0') { 'v4' } elseif ([version](Get-SiluneWindowsVersion $FromVersion) -ge [version]'7.1.0') { 'v6' } else { 'v5' }
    if ($before.config_seal -cnotmatch ('^' + $oldSeal + ':[a-f0-9]{64}$') -or
        ($oldSeal -eq 'v5' -and 'aim_recoil_enabled' -notin $before.PSObject.Properties.Name)) {
        throw "Unexpected source profile from $FromVersion."
    }
    foreach ($operation in '--protect-profile','--selftest') {
        $argsForProfile = @('--config', ('"' + $copy + '"'), $operation)
        $check = Start-Process -FilePath $exe -ArgumentList $argsForProfile -WorkingDirectory $folder -WindowStyle Hidden -PassThru
        if (!$check.WaitForExit(30000)) { $check.Kill(); throw "Profile migration timed out on $operation." }
        if ($check.ExitCode) { throw "Profile migration failed on $operation ($($check.ExitCode))." }
    }
    $after = Get-Content -LiteralPath $copy -Raw | ConvertFrom-Json
    Assert-SiluneCurrentProfile $after
    $trigger = @('capture_fps','monitor','zone','zone_width','zone_height','zone_offset_x','zone_offset_y',
        'trigger_mode','gate_button','color','color_tolerance','trigger_ttl_ms','hold_click_interval_ms','always_enabled')
    foreach ($key in $trigger) {
        if ((ConvertTo-Json -InputObject $before.$key -Compress) -cne (ConvertTo-Json -InputObject $after.$key -Compress)) {
            throw "Migration from $FromVersion changed trigger field $key."
        }
    }
    Write-Host "Verified isolated $oldSeal to v6 migration of the $FromVersion profile."
}

function Test-SiluneUpgradedEditor([string]$PreviousMinor, [string]$ExistingCheckpoint) {
    if (![Environment]::UserInteractive -or (Get-Process -Id $PID).SessionId -eq 0) { throw 'An interactive desktop is required.' }
    $minor = if ([version]$target -ge [version]'1.0.1' -and $target -like '1.*') { ([version]$target).ToString(3) } else { ([version]$target).ToString(2) }
    $checkpoint = Join-Path $data "upgrade-backups/before-v$minor"
    if ($ExistingCheckpoint -and $PreviousMinor -eq $minor) {
        if ((Test-SiluneCheckpoint $checkpoint $backup) -ne $ExistingCheckpoint) { throw 'The original checkpoint changed on upgrade.' }
    } elseif (Test-Path -LiteralPath $checkpoint) { throw 'The checkpoint must be created by the upgraded editor.' }
    $preferences = Join-Path $data 'silune-ui.json'
    try {
        & (Join-Path $PSScriptRoot 'test_silune.ps1') -Exe $exe -UpgradeProfile
        Test-PupueProfile $data 'First editor launch'
        $first = Test-SiluneCheckpoint $checkpoint $backup
        $snapshotDraft = Get-Content -Raw -LiteralPath (Join-Path $checkpoint 'silune-draft.json') | ConvertFrom-Json
        if ($snapshotDraft.base.monitor -ne 1 -or $snapshotDraft.edits.monitor -ne 2 -or
            ($snapshotDraft.base.PSObject.Properties.Name -match '^aim_') -or
            ($snapshotDraft.edits.PSObject.Properties.Name -match '^aim_')) {
            throw 'The new checkpoint must contain the surviving trigger draft only.'
        }
        $prefs = Get-Content -Raw -LiteralPath $preferences | ConvertFrom-Json
        $prefs.soundVolume = 81
        [IO.File]::WriteAllText($preferences, ($prefs | ConvertTo-Json -Compress))
        & (Join-Path $PSScriptRoot 'test_silune.ps1') -Exe $exe -UpgradeProfile
        if ((Test-SiluneCheckpoint $checkpoint $backup) -ne $first -or (Test-Path -LiteralPath "$checkpoint.recovered")) {
            throw 'Reopening with a changed preference replaced the original checkpoint.'
        }
        if ((Get-Content -Raw -LiteralPath $preferences | ConvertFrom-Json).soundVolume -ne 81) { throw 'Updated preference was lost.' }
        $restored = Join-Path $work 'restored profile'
        $restore = Start-Process -FilePath $exe -ArgumentList @('--restore-desktop', ('"' + $checkpoint + '"'), ('"' + $restored + '"')) -WorkingDirectory $work -PassThru -WindowStyle Hidden
        if (!$restore.WaitForExit(30000)) { $restore.Kill(); throw 'Desktop restore timed out.' }
        if ($restore.ExitCode) { throw "Desktop restore failed ($($restore.ExitCode))." }
        foreach ($name in @('.config.json.profiles.json','silune-ui.json','silune-window.json','silune-library.json','silune-draft.json')) {
            $source = if ($name -eq '.config.json.profiles.json') { 'presets.json' } else { $name }
            if ((Get-FileHash -LiteralPath (Join-Path $restored $name)).Hash -ne (Get-FileHash -LiteralPath (Join-Path $checkpoint $source)).Hash) {
                throw "Incorrect restored file: $name"
            }
        }
        if (Test-Path -LiteralPath (Join-Path $backup 'capture-v1.json')) {
            if ((Get-FileHash -LiteralPath (Join-Path $restored 'capture-v1.json')).Hash -ne
                (Get-FileHash -LiteralPath (Join-Path $backup 'capture-v1.json')).Hash) { throw 'Restored capture settings changed.' }
            Invoke-SiluneCatalogFixture $restored restored
            Invoke-SiluneCatalogFixture $data retained
            Invoke-SiluneCatalogFixture $backup restored
        }
        $library = Get-Content -LiteralPath (Join-Path $restored 'silune-library.json') -Raw | ConvertFrom-Json
        $presets = Get-Content -LiteralPath (Join-Path $restored '.config.json.profiles.json') -Raw | ConvertFrom-Json
        $draft = Get-Content -LiteralPath (Join-Path $restored 'silune-draft.json') -Raw | ConvertFrom-Json
        $prefs = Get-Content -LiteralPath (Join-Path $restored 'silune-ui.json') -Raw | ConvertFrom-Json
        if ($library[0].note -cne 'first note' -or $library[1].note -cne 'second note' -or
            $presets.Desk.capture_fps -ne 60 -or $presets.Travel.capture_fps -ne 120 -or
            $draft.base.monitor -ne 1 -or $draft.edits.monitor -ne 2 -or $prefs.soundVolume -ne 32) {
            throw 'The previous workspace was not recovered.'
        }
        $actual = Get-Content -LiteralPath (Join-Path $restored 'config.json') -Raw | ConvertFrom-Json
        Assert-SiluneCurrentProfile $actual
        $old = Get-Content -LiteralPath (Join-Path $backup 'config.json') -Raw | ConvertFrom-Json
        foreach ($field in $presets.Desk.PSObject.Properties.Name) {
            if ($actual.$field -cne $old.$field) { throw "Restored profile mismatch: $field" }
        }
        Write-Host 'Verified the first checkpoint and an isolated restore of both presets, notes, settings and draft.'
    } finally {
        # Return the synthetic preference to its original state for the rollback checks.
        Copy-Item -LiteralPath (Join-Path $backup 'silune-ui.json') -Destination $preferences -Force
    }
}

function Test-PupueProfile([string]$Folder, [string]$Step) {
    foreach ($name in $hashes.Keys) {
        $file = Join-Path $Folder $name
        if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $hashes[$name]) {
            throw "$Step changed $name"
        }
    }
}

function Invoke-SiluneCatalogFixture([string]$Folder, [string]$Stage) {
    & python -X utf8 (Join-Path $PSScriptRoot 'test_upgrade_catalog.py') $Folder $Stage
    if ($LASTEXITCODE -ne 0) { throw "Catalog fixture failed at $Stage" }
}

function Test-PupueUpgrade($Source) {
    $Version = $Source.Version
    $work = Join-Path $env:RUNNER_TEMP ('silune-upgrade-' + [guid]::NewGuid().ToString('N'))
    $old = Join-Path $work 'previous.msi'
    $previousName = $Source.App
    $sameName = $previousName -ceq 'Silune'
    # Test the normal per-user path as well as a forced, isolated legacy path.
    $install = if ($sameName) { Join-Path $env:LOCALAPPDATA 'Programs\Silune' } else { Join-Path $work 'bin' }
    if (Test-Path -LiteralPath $install) { throw 'Refusing to overwrite an existing application folder.' }
    $exe = Join-Path $install "$previousName.exe"
    $data = Join-Path $work 'profile'
    $backup = Join-Path $work 'rollback'
    New-Item -ItemType Directory -Path $work,$data,$backup | Out-Null
    Save-SiluneDownload $Source.Url $old $Source.MsiSha256
    $oldCode = Get-PupueProductCode $old $Version
    if (!$oldCode -or !$newCode -or $oldCode -eq $newCode) { throw 'Expected distinct product codes for a major upgrade.' }
    if ($installer.ProductState($oldCode) -eq 5 -or $installer.ProductState($newCode) -eq 5) {
        throw 'A version under test is already installed.'
    }
    $installed = $null
    $originalData = $env:PUPUE_DATA_DIR
    try {
        $env:PUPUE_DATA_DIR = $data
        Invoke-PupueInstaller /i $old
        $installed = $old
        Test-PupueStart $Version $Source.ExeSha256
        $legacyEditor = $Version -like '7.0.*'
        $fixture = Write-SiluneUpgradeFixture $data $sameName $legacyEditor
        if (Test-SiluneStudioVersion $Version) {
            # Keep the original minimal v1 profile for older releases. The
            # recent patches also exercise replay and per-action bindings
            # through the simplified editor, restart, restore and rollback.
            $captureFile = Join-Path $data 'capture-v1.json'
            $captureJson = if ($Version -ceq '1.0.4') {
                [ordered]@{
                    video = @{ width=1920; height=1080; fps=60; kbps=20000; encoder='hardware' }
                    replay = @{ storage='ssd'; seconds=120; also_record=$false }
                    bindings = @(
                        @{ command='clip'; key=120; modifiers=0; gesture='hold'; hold_ms=500; seconds=$null }
                    )
                    cursor = $false
                } | ConvertTo-Json -Depth 4 -Compress
            } elseif ($Version -cin '1.0.1', '1.0.2', '1.0.3') {
                [ordered]@{
                    video = @{ width=1920; height=1080; fps=120; kbps=35000; encoder='hardware' }
                    capture = @{ borderless=$false; fast_poll=$true }
                    replay = @{ storage='ssd'; seconds=60; also_record=$false }
                    bindings = @(
                        @{ command='clip'; key=124; modifiers=2; gesture='press'; hold_ms=0; seconds=15 }
                        @{ command='clip'; key=124; modifiers=2; gesture='hold'; hold_ms=600; seconds=60 }
                    )
                    cursor = $false
                } | ConvertTo-Json -Depth 4 -Compress
            } else {
                '{"video":{"width":1280,"height":720,"fps":30,"kbps":5000,"encoder":"software"},"cursor":true}'
            }
            [IO.File]::WriteAllText($captureFile, $captureJson)
            $fixture = @($fixture) + 'capture-v1.json'
            Invoke-SiluneCatalogFixture $data create
            Copy-Item -LiteralPath (Join-Path $data 'clips-v1.sqlite3') -Destination $backup
        }
        $hashes = @{}
        foreach ($name in $fixture) {
            $file = Join-Path $data $name
            $hashes[$name] = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
            Copy-Item -LiteralPath $file -Destination $backup
        }
        Test-PupueProfile $backup 'Rollback copy'
        if ($Version -eq '6.0.0') { Test-SilunePreviousOwner $work $exe }
        $previousMinor = ([version]$Version).ToString(2)
        $priorPath = Join-Path $data "upgrade-backups/before-v$previousMinor"
        $priorHash = $null
        if ($legacyEditor) {
            # Create an authentic 7.0 checkpoint before installing the new editor.
            & (Join-Path $PSScriptRoot 'test_silune.ps1') -Exe $exe -UpgradeProfile
            Test-PupueProfile $data "Original $Version editor"
            $priorHash = Test-SiluneCheckpoint $priorPath $backup
            $previousDraft = Get-Content -Raw -LiteralPath (Join-Path $priorPath 'silune-draft.json') | ConvertFrom-Json
            if ($previousDraft.edits.aim_enabled -ne $true -or $previousDraft.edits.aim_recoil_enabled -ne $true) {
                throw 'Expected the original mixed draft in the 7.0 checkpoint.'
            }
        }
        $startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Silune'
        $retired = Join-Path $startMenu 'Silune Studio.lnk'
        if ($Version -eq '0.8.0' -and !(Test-Path -LiteralPath $retired -PathType Leaf)) {
            throw 'The old installer did not exercise the retired Studio shortcut.'
        }
        Invoke-PupueInstaller /i $current
        $installed = $current
        # INSTALLSTATE_DEFAULT (5) means a product is installed for this user.
        if ($installer.ProductState($oldCode) -eq 5 -or $installer.ProductState($newCode) -ne 5) {
            throw 'Windows Installer did not replace the previous product'
        }
        if (Test-Path -LiteralPath (Join-Path $install 'pupue.exe')) { throw 'Legacy executable survived upgrade' }
        $exe = Join-Path $install 'Silune.exe'
        if ($sameName -and (Get-FileHash -LiteralPath $exe).Hash -eq $Source.ExeSha256) {
            throw 'The old Silune.exe was not replaced.'
        }
        if ((Test-Path -LiteralPath $retired) -or
            !(Test-Path -LiteralPath (Join-Path $startMenu 'Silune.lnk') -PathType Leaf)) {
            throw 'Upgraded installer must have one main menu shortcut.'
        }
        Test-PupueProfile $data 'Upgrade'
        Test-PupueStart $target $ExeSha256
        Test-PupueProfile $data 'First startup'
        Test-PupueStart $target $ExeSha256
        Test-PupueProfile $data 'Restart'
        Test-SiluneProfileMigration $Version
        if ($sameName) {
            Test-SiluneUpgradedEditor $previousMinor $priorHash
            Test-PupueProfile $data 'Editor restart and isolated restore'
            if ($priorHash -and (Test-SiluneCheckpoint $priorPath $backup) -ne $priorHash) {
                throw "Upgrade replaced the $Version checkpoint."
            }
        }
        Invoke-PupueInstaller /x $current
        $installed = $null
        if ($installer.ProductState($newCode) -eq 5 -or (Test-Path -LiteralPath $exe)) {
            throw 'The upgraded product survived uninstall.'
        }
        Test-PupueProfile $data 'Uninstall'

        $exe = Join-Path $install "$previousName.exe"
        $env:PUPUE_DATA_DIR = $backup
        Invoke-PupueInstaller /i $old
        $installed = $old
        if ($installer.ProductState($oldCode) -ne 5 -or $installer.ProductState($newCode) -eq 5) {
            throw 'Rollback did not restore the original product.'
        }
        Test-PupueStart $Version $Source.ExeSha256
        Test-PupueProfile $backup 'Rollback'
        Invoke-PupueInstaller /x $old
        $installed = $null
        if ($installer.ProductState($oldCode) -eq 5 -or (Test-Path -LiteralPath $exe)) {
            throw 'The rolled back product survived uninstall.'
        }
        Test-PupueProfile $backup 'Rollback uninstall'
        Test-PupueProfile $data 'Original data after rollback'
        if (Test-SiluneStudioVersion $Version) {
            Invoke-SiluneCatalogFixture $data retained
            Invoke-SiluneCatalogFixture $backup restored
        }
        if ($priorHash -and (Test-SiluneCheckpoint $priorPath $backup) -ne $priorHash) {
            throw "Rollback changed the $Version checkpoint."
        }
        Write-Host "MSI $Version -> $target -> $Version, restart, removal and profile retention OK."
    } finally {
        $env:PUPUE_DATA_DIR = $originalData
        if ($installed) { Invoke-PupueInstaller /x $installed }
    }
}

$newCode = Get-PupueProductCode $current $target
foreach ($source in $sources) {
    Write-Host "Checking $($source.Tag) ($($source.Version)) -> $target on Windows."
    Test-PupueUpgrade $source
}
