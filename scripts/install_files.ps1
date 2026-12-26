# File operations shared by the ZIP installer and its uninstaller.
# An inventory is a record of what was copied, never a source of paths.
$PupueReceiptName = '.pupue-install.json'
$PupueBinaries = @('pupue.exe', 'pupue.exe.sha256', 'pupue.release.json', 'pupue.sbom.json')
$PupueScripts = @('install_files.ps1', 'uninstall.ps1', 'uninstall.cmd')
$PupueDocs = @(
    'LICENSE', 'LICENSE-MIT-PUPUE.txt', 'LICENSE-UNIBOT-GPL-3.0.txt', 'NOTICE-UNIBOT.md',
    'README.md', 'README.en.md', 'CHANGELOG.md', 'SECURITY.md', 'PRIVACY.md', 'SUPPORT.md',
    'CONTRIBUTING.md', 'PERFORMANCE.md', 'THIRD_PARTY_NOTICES.md'
)
$PupuePayload = $PupueBinaries + $PupueDocs + $PupueScripts

function Assert-PupueDirectory {
    param([string]$Path)
    $dir = [IO.DirectoryInfo]::new($Path)
    if (-not $dir.Parent) { throw 'Choose a subdirectory, not the root of a drive.' }
    for (; $dir; $dir = $dir.Parent) {
        $entry = Get-Item -LiteralPath $dir.FullName -Force -ErrorAction SilentlyContinue
        if ($entry -and (-not $entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
            throw "Refusing an installation or data path through a link or file: $($dir.FullName)"
        }
    }
}

function Test-PupueRegularFile {
    param([string]$Path)
    $entry = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    return ($null -ne $entry -and -not $entry.PSIsContainer -and
        -not ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint))
}

function Read-PupueInventory {
    param([string]$Directory)
    Assert-PupueDirectory $Directory
    $file = Join-Path $Directory $PupueReceiptName
    if (-not (Test-PupueRegularFile $file) -or ([IO.FileInfo]::new($file)).Length -gt 16384) {
        throw 'Missing or unsafe installation inventory. Leave this folder intact and install in a new directory.'
    }
    $doc = Get-Content -LiteralPath $file -Encoding UTF8 -Raw | ConvertFrom-Json
    if ($doc.schema -ne 1 -or $doc.directory -isnot [string] -or
        $doc.directory -ine $Directory -or $doc.created_directory -isnot [bool] -or
        $doc.files -isnot [PSCustomObject]) {
        throw 'The installation inventory does not match this directory.'
    }
    $hashes = @{}
    foreach ($entry in $doc.files.PSObject.Properties) {
        if ($entry.Name -cnotin $PupuePayload -or $entry.Value -isnot [string] -or
            $entry.Value -notmatch '\A[0-9a-f]{64}\z') {
            throw 'Unexpected installation inventory entry.'
        }
        $hashes.Add($entry.Name, $entry.Value)
    }
    foreach ($name in ($PupueBinaries + $PupueScripts)) {
        if (-not $hashes.ContainsKey($name)) { throw "Incomplete installation inventory: $name" }
    }
    return @{ CreatedDirectory = $doc.created_directory; Files = $hashes }
}

function Install-PupueFiles {
    param([string]$Directory, [string]$Source, [string]$Scripts)
    Assert-PupueDirectory $Directory
    $receipt = Join-Path $Directory $PupueReceiptName
    $created = -not [IO.Directory]::Exists($Directory)
    $old = @{}
    if (Get-Item -LiteralPath $receipt -Force -ErrorAction SilentlyContinue) {
        $prior = Read-PupueInventory $Directory
        $created = $prior.CreatedDirectory
        $old = $prior.Files
    }

    # Check every collision before writing anything. Retain the user's copies of
    # optional documents, even if they happen to match the distributed files.
    $plan = @()
    foreach ($name in $PupuePayload) {
        $src = if ($name -in $PupueScripts) { Join-Path $Scripts $name } else { Join-Path $Source $name }
        if (-not (Test-PupueRegularFile $src)) {
            if ($name -in $PupueDocs) { continue }
            throw "Missing or unsafe installation source: $src"
        }
        $dst = Join-Path $Directory $name
        $exists = $null -ne (Get-Item -LiteralPath $dst -Force -ErrorAction SilentlyContinue)
        if ($exists -and (-not $old.ContainsKey($name) -or -not (Test-PupueRegularFile $dst) -or
            (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash -ne $old[$name])) {
            if ($name -in $PupueDocs) {
                Write-Warning "Keeping existing document: $dst"
                continue
            }
            throw "Refusing to overwrite an untracked or modified file: $dst. Choose a new installation directory."
        }
        $plan += @{ Name = $name; Source = $src; Target = $dst; Replace = $exists }
    }

    [IO.Directory]::CreateDirectory($Directory) | Out-Null
    Assert-PupueDirectory $Directory
    $hashes = [ordered]@{}
    # Stage beside the destination, then replace each file atomically. Keep a
    # rollback copy of owned files until the new inventory has been committed.
    $changes = @()
    $tmp = Join-Path $Directory ('.pupue-stage-' + [guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($tmp) | Out-Null
    $committed = $false
    $next = Join-Path $tmp $PupueReceiptName
    try {
        foreach ($item in $plan) {
            $stage = Join-Path $tmp $item.Name
            [IO.File]::Copy($item.Source, $stage)
            Unblock-File -LiteralPath $stage -ErrorAction SilentlyContinue
            $hashes[$item.Name] = (Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash
        }
        $doc = [ordered]@{ schema = 1; directory = $Directory; created_directory = $created; files = $hashes }
        [IO.File]::WriteAllText($next, ($doc | ConvertTo-Json -Depth 3))
        foreach ($item in $plan) {
            $stage = Join-Path $tmp $item.Name
            if ($item.Replace) {
                if (-not (Test-PupueRegularFile $item.Target) -or
                    (Get-FileHash -LiteralPath $item.Target -Algorithm SHA256).Hash -ne $old[$item.Name]) {
                    throw "File changed during installation: $($item.Target)"
                }
                [IO.File]::Replace($stage, $item.Target, ($stage + '.previous'))
            } else {
                [IO.File]::Move($stage, $item.Target)
            }
            $changes += $item
        }
        if ($old.Count) {
            [IO.File]::Replace($next, $receipt, ($next + '.previous'))
        } else {
            [IO.File]::Move($next, $receipt)
        }
        $committed = $true
    } catch {
        foreach ($item in $changes) {
            $backup = (Join-Path $tmp $item.Name) + '.previous'
            if ((Test-PupueRegularFile $item.Target) -and
                (Get-FileHash -LiteralPath $item.Target -Algorithm SHA256).Hash -eq $hashes[$item.Name]) {
                if ($item.Replace) {
                    [IO.File]::Replace($backup, $item.Target, (Join-Path $tmp $item.Name))
                } else {
                    [IO.File]::Delete($item.Target)
                }
            }
        }
        throw
    } finally {
        # A failed rollback keeps its .previous copies for recovery.
        foreach ($name in ($PupuePayload + $PupueReceiptName)) {
            $stage = Join-Path $tmp $name
            [IO.File]::Delete($stage)
            if ($committed) { [IO.File]::Delete($stage + '.previous') }
        }
        if ([IO.Directory]::GetFileSystemEntries($tmp).Length) {
            Write-Warning "Some original files need manual recovery in $tmp"
        } else {
            [IO.Directory]::Delete($tmp, $false)
        }
    }
}

function Remove-PupueFiles {
    param([string]$Directory)
    $inventory = Read-PupueInventory $Directory
    # Leave unrelated files, edited copies, links and directories alone. Using
    # File.Delete prevents a replaced file ever being removed as a directory.
    foreach ($name in $PupuePayload) {
        if (-not $inventory.Files.ContainsKey($name)) { continue }
        $path = Join-Path $Directory $name
        if (-not (Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue)) { continue }
        if (-not (Test-PupueRegularFile $path) -or
            (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $inventory.Files[$name]) {
            Write-Warning "Keeping modified or linked entry: $path"
            continue
        }
        [IO.File]::Delete($path)
    }
    [IO.File]::Delete((Join-Path $Directory $PupueReceiptName))
    if ($inventory.CreatedDirectory) {
        # Delete(false) checks emptiness a second time in the filesystem.
        if (-not [IO.Directory]::GetFileSystemEntries($Directory).Length) {
            try { [IO.Directory]::Delete($Directory, $false) }
            catch [IO.IOException] { Write-Warning "Keeping in-use directory: $Directory" }
        }
    }
}

function Remove-PupueProfileData {
    param([string]$LocalAppData)
    if (-not [IO.Path]::IsPathRooted($LocalAppData)) { throw 'Missing absolute LocalAppData directory.' }
    $data = Join-Path $LocalAppData 'Pupue'
    Assert-PupueDirectory $data
    # No directory-wide reset. The same directory can contain a developer's
    # signing material, firmware recovery files, exports and arbitrary data.
    foreach ($name in @('config.json', 'config.json.bak', 'config.json.last-good', '.config.json.profiles.json',
                         'pupue.log', 'pupue.log.1', 'pupue.log.2', 'flash.log', 'crash.log')) {
        $path = Join-Path $data $name
        if (Test-PupueRegularFile $path) { [IO.File]::Delete($path) }
    }
    foreach ($name in @('.config.json.history', '.config.json.bak.history')) {
        $folder = Join-Path $data $name
        if (-not [IO.Directory]::Exists($folder)) { continue }
        $dir = Get-Item -LiteralPath $folder -Force
        if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
        foreach ($entry in (Get-ChildItem -LiteralPath $folder -Force -File)) {
            if (($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                $entry.Name -cnotmatch '\A\d{8}T\d{12}Z-([0-9a-f]{64})\.json\z') { continue }
            if ((Get-FileHash -LiteralPath $entry.FullName -Algorithm SHA256).Hash -eq $Matches[1]) {
                [IO.File]::Delete($entry.FullName)
            }
        }
    }
}
