#requires -Version 7.0
# Run in a separate pwsh process with an interactive Windows desktop.
param(
    [string]$Exe = (Join-Path $PSScriptRoot '../target/release/pupue.exe'),
    [switch]$UpgradeProfile,
    [switch]$Recording
)
$Exe = (Resolve-Path -LiteralPath $Exe -ErrorAction Stop).Path
$metadata = (Get-Item -LiteralPath $Exe).VersionInfo
$appVersion = [version]::new($metadata.FileMajorPart, $metadata.FileMinorPart, $metadata.FileBuildPart)
if ($Recording -and ($UpgradeProfile -or $appVersion -lt [version]'8.0.1' -or
    $env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted')) {
    throw 'Test recording only in the unified menu on a disposable runner.'
}
$triggerOnly = $appVersion -ge [version]'7.1.0'
$optionalInput = $appVersion -ge [version]'8.0.4'
$compact = $appVersion -ge [version]'8.2.2'
$homePage = if ($compact) { 'Запись' } else { 'Обзор' }
$frameClass = if ($optionalInput) { 'Silune.Native.1' } else { 'Silune.WebView2.1' }
$originalUi = $null
$previousData = $env:PUPUE_DATA_DIR
$previousAppDir = $env:PUPUE_APP_DIR
$previousQuiet = $env:SILUNE_QUIET
$previousBrowserArgs = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
try {
    $ErrorActionPreference='Stop'
    $env:SILUNE_QUIET = '1'
    # Only historical upgrade fixtures need a browser accessibility tree.
    if (!$optionalInput) {
      $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "$previousBrowserArgs --force-renderer-accessibility --mute-audio".Trim()
    }
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    if ($UpgradeProfile) {
        $fixture = Get-Item -LiteralPath $previousData
        if ($fixture.Name -cne 'profile' -or $fixture.Parent.Name -cnotmatch '^silune-upgrade-[a-f0-9]{32}$' -or
            $fixture.Parent.Parent.FullName -ine [IO.Path]::GetFullPath($env:RUNNER_TEMP).TrimEnd('\') -or
            ![IO.File]::Exists((Join-Path $previousData 'silune-draft.json'))) { throw 'Expected an isolated upgrade fixture.' }
    } else {
        $env:PUPUE_DATA_DIR=Join-Path ([System.IO.Path]::GetTempPath()) ('silune-ui-'+[guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $env:PUPUE_DATA_DIR|Out-Null
    }
    # A debug build reads the developer sidecar. Keep GUI tests out of
    # the repository as well as out of the signed-in user's local profile.
    if ($env:SILUNE_DEBUG_QA -eq '1' -or $Exe -match '[\\/]target[\\/]debug[\\/]') {
        $env:PUPUE_APP_DIR=$env:PUPUE_DATA_DIR
        if (!$UpgradeProfile -and !$Recording) {
            $defaults = Join-Path $PSScriptRoot '../assets/default-config.json'
            Copy-Item -LiteralPath $defaults -Destination (Join-Path $env:PUPUE_DATA_DIR 'config.json')
        }
    }
    if ($optionalInput -and $UpgradeProfile) {
        $uiPath = Join-Path $env:PUPUE_DATA_DIR 'silune-ui.json'
        $originalUi = [IO.File]::ReadAllBytes($uiPath)
    }
    if ($Recording) {
        if ($optionalInput) {
            # This fixture is created only on a disposable hosted runner.
            # Normal startup and the entire recording path must survive an
            # unreadable legacy controller file without replacing its bytes.
            $invalidProfile = Join-Path $env:PUPUE_DATA_DIR 'config.json'
            [IO.File]::WriteAllText($invalidProfile, '{broken')
            $originalDigest = (Get-FileHash -LiteralPath $invalidProfile).Hash
        }
        @{ directory=$env:PUPUE_DATA_DIR } | ConvertTo-Json -Compress |
          Set-Content -LiteralPath (Join-Path $env:PUPUE_DATA_DIR 'capture-v1.json') -Encoding utf8NoBOM
    }
    $out=Join-Path $env:PUPUE_DATA_DIR 'out.log'
    $err=Join-Path $env:PUPUE_DATA_DIR 'err.log'
    Add-Type -TypeDefinition @"
    using System;
    using System.Runtime.InteropServices;
    public class SiluneWindowTest{
      [DllImport("user32.dll")]private static extern int GetWindowRgn(IntPtr h,IntPtr region);
      [DllImport("gdi32.dll")]private static extern IntPtr CreateRectRgn(int x,int y,int w,int h);
      [DllImport("gdi32.dll")]private static extern bool PtInRegion(IntPtr r,int x,int y);
      [DllImport("gdi32.dll")]private static extern bool DeleteObject(IntPtr r);
      public static void CheckCorners(IntPtr h, int width, int height, bool full) {
        IntPtr r = CreateRectRgn(0,0,1,1);
        try {
          int kind = GetWindowRgn(h,r);
          if (full) {
            if (kind != 0) throw new Exception("Stale mask in fullscreen");
            return;
          }
          if (kind == 0 || PtInRegion(r,0,0) || !PtInRegion(r,width/2,0))
            throw new Exception("Missing rounded frame or wrong size");
          int radius = ((int)GetDpiForWindow(h)*22+48)/96;
          for (int y=0;y<=radius;y++)
            for (int x=0;x<=radius;x++) {
              bool inside = PtInRegion(r,x,y);
              if (inside != PtInRegion(r,width-1-x,y)
                || inside != PtInRegion(r,x,height-1-y)
                || inside != PtInRegion(r,width-1-x,height-1-y))
                throw new Exception("Asymmetric corner mask at "+x+","+y);
            }
        } finally { DeleteObject(r); }
      }
      [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
      [DllImport("user32.dll")]public static extern bool ShowWindowAsync(IntPtr h,int cmd);
      [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowEx(IntPtr parent,IntPtr current,string cls,string name);
      [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint id);
      [DllImport("user32.dll")]private static extern bool IsWindowVisible(IntPtr hwnd);
      public static void CheckSingleWindow(IntPtr main, uint pid) {
        IntPtr candidate = IntPtr.Zero;
        int count = 0;
        while ((candidate = FindWindowEx(IntPtr.Zero, candidate, null, null)) != IntPtr.Zero) {
          uint owner;
          GetWindowThreadProcessId(candidate, out owner);
          if (owner != pid || !IsWindowVisible(candidate)) continue;
          if (candidate != main) throw new Exception("Unexpected second application window");
          count++;
        }
        if (count != 1) throw new Exception("The main window must stay visible");
      }
      [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int width,int height,uint flags);
      [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
    }
"@
    function Find-OwnSiluneWindow{
     $h=[IntPtr]::Zero
     do {
      $h=[SiluneWindowTest]::FindWindowEx([IntPtr]::Zero,$h,$frameClass,'Silune')
      [uint32]$owner=0
      [void][SiluneWindowTest]::GetWindowThreadProcessId($h,[ref]$owner)
      if($owner -eq $proc.Id){return $h}
     }while($h -ne [IntPtr]::Zero)
     return [IntPtr]::Zero
    }
    $launchOptions = @{}
    if (!$optionalInput -or !($Recording -or $UpgradeProfile)) {
        $launchOptions.ArgumentList = '--silune'
    }
    $proc=Start-Process -FilePath $exe @launchOptions -WorkingDirectory $env:PUPUE_DATA_DIR -RedirectStandardError $err -RedirectStandardOutput $out -PassThru -WindowStyle Hidden
    $h=[IntPtr]::Zero
    try{
     function Wait-SiluneWindow {
       for($n=0;$n -lt 100;$n++){
         if($proc.HasExited){Get-Content -LiteralPath $err;throw "Launch failed $($proc.ExitCode)"}
         $h=Find-OwnSiluneWindow
         if($h -ne [IntPtr]::Zero){break}
         Start-Sleep -Milliseconds 120
       }
       if($h -eq [IntPtr]::Zero){throw 'Window missing'}
       if ($optionalInput) {
         # The HWND exists while the first Direct2D frame and accessibility
         # provider are being prepared. Wait for the process to dispatch.
         if (!$proc.WaitForInputIdle(10000)) {throw 'Native window has no responsive message loop'}
       }
       [void][SiluneWindowTest]::ShowWindowAsync($h,4)
       return $h
     }
     $h=Wait-SiluneWindow
     $root=[System.Windows.Automation.AutomationElement]::FromHandle($h)
     function Find-SiluneControl([string]$name, [switch]$Enabled) {
        $q=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty,$name)
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $limit=if ($name -in @('Триггер','Запись','Воспроизвести') -or $UpgradeProfile) {30000} else {8000}
        while ($clock.ElapsedMilliseconds -lt $limit) {
          if ($proc.HasExited) {throw "Window exited while waiting for $name"}
          try {
            $current=[System.Windows.Automation.AutomationElement]::FromHandle($h)
            $item=$current.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$q)
            if ($null -ne $item -and ($item.Current.IsEnabled -or (!$Enabled -and $name -notin @('Проверить запись','Воспроизвести','Формат','Отменить правку','Повторить правку','Экспорт MP4','Открыть результат')))) {
              if ($name -eq 'Триггер') {Write-Host "Desktop controls ready after $($clock.ElapsedMilliseconds) ms"}
              return $item
            }
          } catch [System.Windows.Automation.ElementNotAvailableException] {
            # The first accessible provider can be replaced during navigation.
          }
          Start-Sleep -Milliseconds 150
        }
        $latest=[System.Windows.Automation.AutomationElement]::FromHandle($h)
        $visibleTree=$latest.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
        $prefsFile=Join-Path $env:PUPUE_DATA_DIR 'silune-ui.json'
        $optIn=if (Test-Path -LiteralPath $prefsFile) {
            $prefs=Get-Content -Raw -LiteralPath $prefsFile|ConvertFrom-Json -AsHashtable
            if ($prefs -is [Collections.IDictionary]) { $prefs['showTrigger'] }
        }
        throw "Control missing $name after $($clock.ElapsedMilliseconds) ms (window $($latest.Current.BoundingRectangle), $($visibleTree.Count) accessible nodes, developer opt-in $optIn)"
     }
     function Wait-SiluneSetting([string]$File, [string]$Key, $Expected) {
        $path = Join-Path $env:PUPUE_DATA_DIR $File
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($clock.Elapsed.TotalSeconds -lt 8) {
          if ($proc.HasExited) { throw "Editor exited while saving $Key ($($proc.ExitCode))" }
          if ([IO.File]::Exists($path)) {
            try {
              $data = [IO.File]::ReadAllText($path) | ConvertFrom-Json -ErrorAction Stop
              # An upgraded profile legitimately omits new settings until
              # the first atomic write. StrictMode must poll that case too.
              if ($null -ne $data -and $null -ne $data.PSObject.Properties[$Key] -and
                  $data.$Key -eq $Expected) { return $data }
            } catch [IO.IOException] {
              # The profile is being replaced. Retry within the same deadline.
            }
          }
          Start-Sleep -Milliseconds 100
        }
        throw "The editor did not persist $Key in $File"
     }
     function Invoke-SiluneClick([string]$name) {
        $el=Find-SiluneControl $name -Enabled
        $pattern=$null
        if ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
            $pattern.Invoke()
        } elseif ($el.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
            # WebView2 exposes disclosure buttons with aria-expanded through
            # ExpandCollapse rather than Invoke on some Windows versions.
            if ($pattern.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Collapsed) {
                $pattern.Expand()
            } elseif ($pattern.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Expanded) {
                $pattern.Collapse()
            } else {
                throw "Unexpected disclosure state for $name"
            }
        } elseif ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            $pattern.Toggle()
        } elseif ($el.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
            $pattern.Select()
        } else {
            $available = @($el.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ', '
            throw "No supported action on $name ($($el.Current.ControlType.ProgrammaticName), $available)"
        }
        Start-Sleep -Milliseconds 200
     }
     function Open-SiluneDevelopers {
        $settings = Find-SiluneControl 'Настройки'
        $invoke = $settings.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        for ($press=0;$press -lt 10;$press++) { $invoke.Invoke(); Start-Sleep -Milliseconds 80 }
        [void](Find-SiluneControl 'Показывать раздел «Триггер»')
     }
     function Assert-SiluneRecordingMenu([string]$ready) {
        [void](Find-SiluneControl $ready)
        $current=[System.Windows.Automation.AutomationElement]::FromHandle($h)
        foreach ($absent in 'Обзор','Silune Lab','Сцены','Виртуальная камера','Прямой эфир','Ключ трансляции',
                 'Слои записи','Микшер','Локальное управление · WebSocket','Показывать раздел «Триггер»') {
            $condition = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty,$absent)
            if ($current.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$condition)) {
                throw "Unexpected control in the recording interface ($ready): $absent"
            }
        }
        [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
     }
     function Test-SiluneCorners([bool]$FullScreen = $false) {
        $size = $root.Current.BoundingRectangle
        [SiluneWindowTest]::CheckCorners($h, $size.Width, $size.Height, $FullScreen)
        Write-Host "Window mask OK $($size.Width) x $($size.Height)"
     }
     function Assert-No3DButtons([string]$page, [string]$readyControl) {
        # Wait for the page content, since the navigation stays visible during a switch.
        [void](Find-SiluneControl $readyControl)
        $condition = [System.Windows.Automation.PropertyCondition]::new(
          [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
          [System.Windows.Automation.ControlType]::Button)
        $current = [System.Windows.Automation.AutomationElement]::FromHandle($h)
        $buttons = $current.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
        if (!$buttons.Count) { throw "No accessible buttons on $page" }
        foreach ($button in $buttons) {
          if ($button.Current.Name -match '\b3D\b') {
            throw "Unexpected 3D button on $page ($($button.Current.Name))"
          }
        }
     }
     if ($optionalInput) {
       [void](Find-SiluneControl 'Запись')
       [void](Find-SiluneControl 'Клипы')
       $proc.Refresh()
       $embedded = @($proc.Modules | Where-Object { $_.ModuleName -match '(?i)webview|libcef|node\.dll' })
       $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($proc.Id)" | Where-Object {
           $_.Name -match '(?i)webview|chrome|node\.exe|electron'
       })
       if ($embedded.Count -or $children.Count) { throw 'Unexpected embedded browser dependency in the desktop app.' }
       Write-Host ('PASS native Rust window, no browser library or child. Private memory {0:N1} MiB' -f ($proc.PrivateMemorySize64 / 1MB))
       $root=[System.Windows.Automation.AutomationElement]::FromHandle($h)
       foreach ($absent in 'Триггер','Цветовой триггер','Диагностика','Профили','Настройки разработчика') {
         $condition = [System.Windows.Automation.PropertyCondition]::new(
             [System.Windows.Automation.AutomationElement]::NameProperty,$absent)
         if ($root.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$condition)) { throw "Unexpected control at startup: $absent" }
       }
       if ($UpgradeProfile -and ![Linq.Enumerable]::SequenceEqual[byte]($originalUi, [IO.File]::ReadAllBytes($uiPath))) {
         throw 'Startup changed preferences before the user opted in.'
       }
       if (!$Recording) {
         Open-SiluneDevelopers
         $label='Показывать раздел «Триггер»'
         # A cold launch can initially return the generic Win32 provider.
         # Refresh the root after the application has published its controls.
         $root=[System.Windows.Automation.AutomationElement]::FromHandle($h)
         $matching = [System.Windows.Automation.PropertyCondition]::new(
             [System.Windows.Automation.AutomationElement]::NameProperty,$label)
         $revealed=$false
         foreach ($opt in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,$matching)) {
           $toggle=$null
           if ($opt.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern,[ref]$toggle)) {
             $toggle.Toggle(); $revealed=$true; break
           }
           if ($opt.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$toggle)) {
             $toggle.Invoke(); $revealed=$true; break
           }
         }
         if (!$revealed) {throw 'Input tools switch unavailable.'}
         $ui = Wait-SiluneSetting 'silune-ui.json' 'showTrigger' $true
         if ($ui.startTrigger -ne $false) {throw 'Visibility enabled a device session.'}
         Write-Host 'PASS ten Settings activations reveal the optional input tools without starting a device session.'
       }
     }
     if ($UpgradeProfile) {
       # Recovery is modal. Check both choices without dismissing it or
       # assuming the navigation behind it is accessible on old versions.
       [void](Find-SiluneControl 'Удалить черновик')
       [void](Find-SiluneControl 'Восстановить')
       Write-Host "The installed $appVersion editor offered recovery of a usable draft."
       return
     }
     if (!$optionalInput -or !$Recording) { [void](Find-SiluneControl 'Триггер') }
     if ($Recording) {
       $work=$env:PUPUE_DATA_DIR
       function Get-ControllerDigest {
         $settings = Join-Path $work 'config.json'
         if (Test-Path -LiteralPath $settings) { return (Get-FileHash -LiteralPath $settings).Hash }
         return 'absent'
       }
       $before=Get-ControllerDigest
       if ($optionalInput -and $before -cne $originalDigest) {
         throw 'Startup replaced an unreadable controller profile.'
       }
       Invoke-SiluneClick 'Запись'
       if ($compact) {
         Assert-SiluneRecordingMenu 'Начать запись'
         Invoke-SiluneClick 'Выбрать источник'
         Invoke-SiluneClick 'Дополнительно'
         [void](Find-SiluneControl 'Показывать курсор')
         Invoke-SiluneClick 'Назад'
         Invoke-SiluneClick 'Настройки'
         Assert-SiluneRecordingMenu 'Горячие клавиши'
         [void](Find-SiluneControl 'Папки и место')
         Write-Host 'PASS recording and settings expose capture controls without broadcast or developer actions'
       } else {
         [void](Find-SiluneControl 'Показывать курсор')
       }
       if (!$compact -and $appVersion -ge [version]'8.2.0') {
         # Check navigation and persistence without granting camera access,
         # selecting a personal source or starting an external stream.
         [void](Find-SiluneControl 'Виртуальная камера')
         Invoke-SiluneClick 'Прямой эфир'
         [void](Find-SiluneControl 'Ключ трансляции')
         [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
         Invoke-SiluneClick 'Назад'
         Invoke-SiluneClick 'Сцены'
         Invoke-SiluneClick 'Добавить слой'
         Invoke-SiluneClick 'Сплошной цвет'
         Invoke-SiluneClick 'Применить'
         Invoke-SiluneClick 'Выбрать для записи'
         Invoke-SiluneClick 'Снять выбор сцены'
         [void](Find-SiluneControl 'Выбрать для записи')
         [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
         Invoke-SiluneClick 'Запись'
         [void](Find-SiluneControl 'Показывать курсор')
         Write-Host 'PASS optional camera entry, broadcast settings, colour scene and source release in the installed app'
       }
       if ($appVersion -ge [version]'8.0.5') {
         $sheets = @('Правила приложений')
         if (!$compact) { $sheets += 'Слои записи','Моменты и клипы' }
         foreach ($sheet in $sheets) {
           Invoke-SiluneClick $sheet
           if ($appVersion -ge [version]'8.2.1' -and $sheet -eq 'Правила приложений') {
             [void](Find-SiluneControl 'Установленные игры')
           }
           if ($sheet -eq 'Моменты и клипы') {
             [void](Find-SiluneControl 'Сохранять клип при добавлении метки')
           } else {
             [void](Find-SiluneControl 'Выбрать источник')
           }
           [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
           Invoke-SiluneClick 'Назад'
         }
         if (Test-Path -LiteralPath (Join-Path $work 'recording-rules-v1.json')) {
           throw 'Viewing capture rules must not create one.'
         }
         Write-Host ('PASS installed options in one window: ' + ($sheets -join ', '))
       }
       if ($appVersion -ge [version]'8.0.2') {
         Invoke-SiluneClick 'Горячие клавиши'
         Invoke-SiluneClick 'Добавить сочетание'
         [void](Find-SiluneControl 'Назначить')
         [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
         Invoke-SiluneClick 'Удалить'
         Invoke-SiluneClick 'Применить'
         $watch=[Diagnostics.Stopwatch]::StartNew()
         do {
           Start-Sleep -Milliseconds 100
           $editor=Get-Content -LiteralPath (Join-Path $work 'capture-v1.json') -Raw | ConvertFrom-Json
           $bindings=$editor.PSObject.Properties['bindings']
         } while ($null -eq $bindings -and $watch.Elapsed.TotalSeconds -lt 8)
         if ($null -eq $bindings -or $bindings.Value -isnot [array] -or $bindings.Value.Count -ne 0 -or
             $editor.directory -ine $work) {
           throw 'Shortcut settings were not saved or the video folder changed.'
         }
         Write-Host 'PASS installed shortcut editor and retained video folder'
       }
       [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
       if ($compact) { Open-SiluneDevelopers }
       Invoke-SiluneClick 'Silune Lab'
       Invoke-SiluneClick 'Проверить запись'
       $watch=[Diagnostics.Stopwatch]::StartNew()
       do {
         Start-Sleep -Milliseconds 150
         [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
         $outputs=@(Get-ChildItem -LiteralPath $work -Filter 'Lab *.mp4' -File)
       } while (!$outputs.Count -and !$proc.HasExited -and $watch.Elapsed.TotalSeconds -lt 45)
       if ($outputs.Count -ne 1 -or $outputs[0].Length -lt 4096) { throw 'Lab produced no recording.' }
       [void](Find-SiluneControl 'Проверить запись')
       if ($optionalInput) {
         Invoke-SiluneClick 'Клипы'
         if ($compact) {
           Assert-SiluneRecordingMenu 'Фильтры'
           Invoke-SiluneClick 'Фильтры'
           [void](Find-SiluneControl 'Только повторы')
           [void](Find-SiluneControl 'Сначала большие')
           Invoke-SiluneClick 'Назад'
         }
         Invoke-SiluneClick ('Воспроизвести · ' + $outputs[0].BaseName)
         if ($appVersion -lt [version]'8.2.3') { Invoke-SiluneClick 'Воспроизвести' }
         [void](Find-SiluneControl 'Пауза')
         if ($appVersion -ge [version]'8.2.3') {
           Invoke-SiluneClick 'Пауза'
           Invoke-SiluneClick 'Воспроизвести'
           [void](Find-SiluneControl 'Пауза')
         }
         [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
         Invoke-SiluneClick 'Назад'
         Write-Host 'PASS installed library opened the actual silent Lab file with playback in the same window.'
         if ($appVersion -ge [version]'8.0.6') {
           $sourceDigest = (Get-FileHash -LiteralPath $outputs[0].FullName).Hash
           Invoke-SiluneClick 'Монтаж'
           Invoke-SiluneClick 'Формат'
           Invoke-SiluneClick '9:16'
           Invoke-SiluneClick '360'
           Invoke-SiluneClick 'Применить'
           Invoke-SiluneClick 'Отменить правку'
           Invoke-SiluneClick 'Повторить правку'
           [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
           Invoke-SiluneClick 'Экспорт MP4'
           $watch.Restart()
           do {
             Start-Sleep -Milliseconds 200
             [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
             $exports = @(Get-ChildItem -LiteralPath $work -Filter 'Silune Edit *.mp4' -File)
           } while (!$exports.Count -and !$proc.HasExited -and $watch.Elapsed.TotalSeconds -lt 90)
           if ($exports.Count -ne 1 -or $exports[0].Length -lt 4096) { throw 'Editor did not publish one MP4.' }
           if ((Get-FileHash -LiteralPath $outputs[0].FullName).Hash -cne $sourceDigest) { throw 'Editor changed the source movie.' }
           if (@(Get-ChildItem -LiteralPath $work -Force -Filter '.silune-render-*').Count) { throw 'Editor left working files behind.' }
           Invoke-SiluneClick 'Открыть результат'
           if ($appVersion -lt [version]'8.2.3') { Invoke-SiluneClick 'Воспроизвести' }
           [void](Find-SiluneControl 'Пауза')
           [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
           Invoke-SiluneClick 'Назад'
           Invoke-SiluneClick 'Назад'
           Write-Host 'PASS installed timeline, portrait export, undo/redo, playback and byte-identical source'
           if ($appVersion -ge [version]'8.2.1') {
             Invoke-SiluneClick 'Сведения'
             [void](Find-SiluneControl 'Копировать файл')
             foreach ($action in @('Извлечь все дорожки AAC в M4A', 'Экспорт MP4')) {
               $audioOnly = $action -like '*M4A'
               $pattern = if ($audioOnly) { 'Silune Copy *.m4a' } else { 'Silune Compact *.mp4' }
               Invoke-SiluneClick $action
               $watch.Restart()
               do {
                 Start-Sleep -Milliseconds 200
                 [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
                 $result = @(Get-ChildItem -LiteralPath $work -Filter $pattern -File)
               } while (!$result.Count -and !$proc.HasExited -and $watch.Elapsed.TotalSeconds -lt 90)
               if ($result.Count -ne 1 -or $result[0].Length -lt 4096) { throw "Missing or empty output for $action." }
               if (!$audioOnly -and $result[0].Length -gt 10000000) { throw 'Compact export exceeded the default limit.' }
               Write-Host "PASS $action $($result[0].Length) bytes"
             }
             if ((Get-FileHash -LiteralPath $outputs[0].FullName).Hash -cne $sourceDigest) { throw 'Clip export changed the Lab file.' }
             Invoke-SiluneClick 'Назад'
           }
         }
       }
       Invoke-SiluneClick $homePage
       if ($optionalInput) { [void](Find-SiluneControl 'Начать запись') }
       else { [void](Find-SiluneControl 'Цветовой триггер') }
       [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
       if ((Get-ControllerDigest) -cne $before -or @(Get-ChildItem -LiteralPath $work -Filter '*.partial').Count) {
         throw 'Lab changed controller settings or left an incomplete recording.'
       }
       Write-Host 'PASS installed Silune, Recording and silent Lab in one window, original controller state'
       return
     }
     $bounds = $root.Current.BoundingRectangle
     $scale = [SiluneWindowTest]::GetDpiForWindow($h) / 96.0
     Write-Host "Window $($bounds.Width) x $($bounds.Height) at scale $scale"
     if ($bounds.Width -gt 888*$scale+1 -or $bounds.Height -gt 576*$scale+1) {throw 'Default window is too large'}
     Test-SiluneCorners
     Invoke-SiluneClick 'На весь экран'
     Test-SiluneCorners $true
     Invoke-SiluneClick 'На весь экран'
     Test-SiluneCorners
     Invoke-SiluneClick 'Silune Lab'
     [void](Find-SiluneControl 'Начать')
     if ($appVersion -ge [version]'7.0.1') {
       Invoke-SiluneClick 'Пиксель'
       $label = if ($appVersion -lt [version]'8.0.1') { 'Открыть окно теста' } else { 'Запустить проверку' }
       $launch = Find-SiluneControl $label
       if ($launch.Current.IsEnabled) { throw 'Offline Lab must keep the board test disabled.' }
     }
     Write-Host "Lab ready without device access"
     Invoke-SiluneClick $homePage
     $homeReady=if($optionalInput){'Начать запись'}else{'Цветовой триггер'}
     Assert-No3DButtons $homePage $homeReady
     Invoke-SiluneClick 'Триггер'
     Assert-No3DButtons 'Триггер / Захват' 'Выбрать центр зоны на мониторе'
     $i=Find-SiluneControl 'Применить'
     Write-Host "Apply button $($i.Current.Name)"
     $spin=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition) |Where-Object {$_.Current.Name -eq 'Допуск цвета' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Spinner'}|Select-Object -First 1
     $valuePattern=$spin.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
     $changedTolerance=if ($valuePattern.Current.Value -eq '69') {68} else {69}
     $valuePattern.SetValue([string]$changedTolerance)
     Start-Sleep -Milliseconds 300
     Invoke-SiluneClick 'Применить'
     $profile = Wait-SiluneSetting 'config.json' 'color_tolerance' $changedTolerance
     Write-Host "Saved $($profile.color_tolerance)"
     $legacyPages = @('Наведение','Отдача')
     $pages = @('Профили','Диагностика')
     if ($triggerOnly) {
       if ($profile.config_seal -cnotmatch '^v6:[a-f0-9]{64}$' -or ($profile.PSObject.Properties.Name -match '^aim_')) {
         throw 'Saving trigger settings must produce a v6 profile without retired fields.'
       }
       foreach ($removed in $legacyPages) {
         $condition = [System.Windows.Automation.PropertyCondition]::new(
           [System.Windows.Automation.AutomationElement]::NameProperty, $removed)
         if ($root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
           throw "Unexpected navigation item: $removed"
         }
       }
     } else {
       $pages = $legacyPages + $pages
     }
     $distribution = (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../packaging/distribution.txt')).Trim()
     if ($distribution -eq 'bundled') { $pages += 'Прошивка' }
     foreach($page in ($pages + @('Настройки',$homePage))) {
      Invoke-SiluneClick $page
      if ($optionalInput -and $page -in @('Профили','Диагностика')) {
        # Native detail sheets temporarily replace navigation in the accessibility tree.
        Invoke-SiluneClick 'Назад'
        [void](Find-SiluneControl 'Применить')
      }
      if ($page -eq 'Настройки') {
        if ($appVersion -lt [version]'8.0.1') {
          Invoke-SiluneClick 'Открыть'
          Test-SiluneCorners
          Invoke-SiluneClick 'Вернуться'
          Test-SiluneCorners
        } else {
          if ($compact) { Invoke-SiluneClick 'Персонализация' }
          [void](Find-SiluneControl 'Уменьшить движение')
          [SiluneWindowTest]::CheckSingleWindow($h, $proc.Id)
          foreach ($removed in 'Компактное окно','Вернуться') {
            $condition = [System.Windows.Automation.PropertyCondition]::new(
              [System.Windows.Automation.AutomationElement]::NameProperty, $removed)
            if ($root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
              throw "Retired widget action still present: $removed"
            }
          }
        }
        $condition = [System.Windows.Automation.PropertyCondition]::new(
          [System.Windows.Automation.AutomationElement]::NameProperty, 'Уменьшить движение')
        $toggles = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
        $toggled = $false
        foreach ($el in $toggles) {
          $pattern = $null
          if ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            $pattern.Toggle()
          } elseif ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
            $pattern.Invoke()
          } else { continue }
          $toggled = $true
          break
        }
        if (!$toggled) {throw 'Failed to find the motion switch'}
        [void](Wait-SiluneSetting 'silune-ui.json' 'still' $true)
        if ($compact) { Invoke-SiluneClick 'Назад' }
      }
      Write-Host "Visited $page"
     }
     # Only change the rectangle of the process that owns this isolated profile.
     $target = [int[]]@(($bounds.X+10), ($bounds.Y+8), ($bounds.Width-16), ($bounds.Height-12))
     if (![SiluneWindowTest]::SetWindowPos($h, [IntPtr]::Zero, $target[0], $target[1], $target[2], $target[3], 20)) {
       throw 'Could not move test window'
     }
     [void][SiluneWindowTest]::PostMessage($h, 0x0232, [IntPtr]::Zero, [IntPtr]::Zero)
     $file = Join-Path $env:PUPUE_DATA_DIR 'silune-window.json'
     for ($i=0; $i -lt 30 -and !(Test-Path -LiteralPath $file); $i++) { Start-Sleep -Milliseconds 100 }
     if (!(Test-Path -LiteralPath $file)) { throw 'Window placement missing' }
     foreach ($test in 'saved','detached') {
       [void][SiluneWindowTest]::PostMessage($h,16,[IntPtr]::Zero,[IntPtr]::Zero)
       if (!$proc.WaitForExit(6000) -or $proc.ExitCode -ne 0) { throw 'Restart failed' }
       if ($optionalInput -and $test -eq 'saved') {
         $lastDraft = Join-Path $env:PUPUE_DATA_DIR 'silune-draft.json'
         $savedDraft = if (Test-Path -LiteralPath $lastDraft) {
           Get-Content -Raw -LiteralPath $lastDraft | ConvertFrom-Json
         }
         if ($null -ne $savedDraft -and $savedDraft.edits) {
           throw 'A completed profile save left an unapplied draft on disk.'
         }
       }
       $h=[IntPtr]::Zero
       if ($test -eq 'detached') {
         # Simulate stored coordinates from a monitor that no longer exists.
         Set-Content -LiteralPath $file -Encoding utf8 -Value '{"rect":[500000,500000,500888,500576],"dpi":96}'
       }
       $proc=Start-Process -FilePath $exe -ArgumentList '--silune' -WorkingDirectory $env:PUPUE_DATA_DIR -RedirectStandardError $err -RedirectStandardOutput $out -PassThru -WindowStyle Hidden
       $h=Wait-SiluneWindow
       $root=[System.Windows.Automation.AutomationElement]::FromHandle($h)
       [void](Find-SiluneControl 'Триггер')
       $r=$root.Current.BoundingRectangle
       $actual = @($r.X,$r.Y,$r.Width,$r.Height) -join ','
       $expected = if ($test -eq 'saved') { $target -join ',' } else {
         @($bounds.X,$bounds.Y,$bounds.Width,$bounds.Height) -join ','
       }
       if ($actual -ne $expected) { throw "Placement $test expected $expected, found $actual" }
       $pref = Join-Path $env:PUPUE_DATA_DIR 'silune-ui.json'
       if (!(Get-Content -Raw -LiteralPath $pref | ConvertFrom-Json).still) {throw 'Preference lost on restart'}
       Test-SiluneCorners
       Write-Host "Placement $test OK $actual"
     }
    } finally{
     if($h -ne [IntPtr]::Zero -and !$proc.HasExited){[void][SiluneWindowTest]::PostMessage($h,16,[IntPtr]::Zero,[IntPtr]::Zero)}
     if(!$proc.WaitForExit(6000)){$proc.Kill(); throw 'Window did not close'}
     Get-Content -LiteralPath $err -Encoding utf8 -TotalCount 6
     if ($proc.ExitCode -ne 0) {throw "Process exited with $($proc.ExitCode)"}
     if ($null -ne $originalUi) {
       # Undo only the intentional developer opt-in in the isolated upgrade
       # fixture. Startup bytes were checked before exercising this switch.
       $was=[Text.Encoding]::UTF8.GetString($originalUi) | ConvertFrom-Json
       $saved=[IO.File]::ReadAllText($uiPath) | ConvertFrom-Json
       foreach($item in $was.PSObject.Properties) {
         if ($item.Value -cne $saved.($item.Name)) {throw "Opt-in lost the existing $($item.Name) preference."}
       }
       [IO.File]::WriteAllBytes($uiPath,$originalUi)
     }
    }
} finally {
    $env:PUPUE_DATA_DIR = $previousData
    $env:PUPUE_APP_DIR = $previousAppDir
    $env:SILUNE_QUIET = $previousQuiet
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $previousBrowserArgs
}
