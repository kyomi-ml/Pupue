#requires -Version 7.0
# Run in a separate pwsh -STA process on an interactive Windows desktop.
param([string]$Probe=(Join-Path $PSScriptRoot '../target/debug/examples/xbutton2.exe'))
$ErrorActionPreference='Stop'
$probePath=(Resolve-Path -LiteralPath $Probe).Path
Add-Type -AssemblyName PresentationFramework
[xml]$layout=@'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        Title="Silune · Проверка мыши" Width="490" Height="218" WindowStyle="None" AllowsTransparency="True"
        WindowStartupLocation="CenterScreen" Background="Transparent" ResizeMode="NoResize" Topmost="True">
 <Border Background="#FC151618" CornerRadius="21" BorderBrush="#525457" BorderThickness="1" Padding="26,20">
  <Grid>
   <Grid.RowDefinitions>
    <RowDefinition Height="34"/><RowDefinition Height="*"/><RowDefinition Height="38"/>
   </Grid.RowDefinitions>
   <TextBlock Text="SILUNE    /    ПРОВЕРКА МЫШИ" Foreground="#AEB1B6" FontSize="13" FontWeight="SemiBold"/>
   <Button Name="CloseTest" Content="Закрыть" HorizontalAlignment="Right" VerticalAlignment="Top" Background="#36373B" Foreground="#F6F6F6" BorderThickness="0" Padding="12,4"/>
   <StackPanel Grid.Row="1" VerticalAlignment="Center">
    <TextBlock Name="Prompt" Text="Проверяю связь…" Foreground="White" FontSize="28" FontWeight="SemiBold"/>
    <TextBlock Name="Help" Text="Пока не нажимай кнопки мыши." Foreground="#D7D8DC" FontSize="16" Margin="0,6,0,0"/>
   </StackPanel>
   <TextBlock Name="Status" Grid.Row="2" Text="Arduino Leonardo   ·   RawHID" VerticalAlignment="Bottom" Foreground="#AEB1B6" FontSize="13"/>
  </Grid>
 </Border>
</Window>
'@
$window=[Windows.Markup.XamlReader]::Load([Xml.XmlNodeReader]::new($layout))
$promptText=$window.FindName('Prompt')
$helpText=$window.FindName('Help')
$statusText=$window.FindName('Status')
$window.FindName('CloseTest').Add_Click({$window.Close()})
$window.Add_KeyDown({if($_.Key -eq 'Escape'){$window.Close()}})
$dir=Join-Path ([System.IO.Path]::GetTempPath()) ('silune-button-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $dir|Out-Null
$out=Join-Path $dir 'status.log'
$err=Join-Path $dir 'probe.err'
$timer=[Windows.Threading.DispatcherTimer]::new()
$timer.Interval=[TimeSpan]::FromMilliseconds(65)
$state=@{count=0;good=$false;finished=$null}
$probeProcess=Start-Process -FilePath $probePath -WorkingDirectory $dir -WindowStyle Hidden -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
try {
 $timer.Add_Tick({
   if ($state.finished) {
     if (([DateTime]::UtcNow-$state.finished).TotalSeconds -gt 3.5) {$window.Close()}
     return
   }
   $lines=@(Get-Content -LiteralPath $out -ErrorAction SilentlyContinue)
   while($state.count -lt $lines.Count) {
     $line=$lines[$state.count]
     $state.count++
     Write-Host $line
     switch -Wildcard ($line) {
       'READY*' {
          $promptText.Text='Отпусти XButton 2'
          $helpText.Text='Дождись подсказки для нового нажатия.'
          $statusText.Text='Плата подключена   ·   STOP подтверждён'
       }
       'STEP Press*' {
          $promptText.Text='Нажми и удерживай XButton 2'
          $helpText.Text='Передняя боковая кнопка мыши. Жди подсказки.'
          $statusText.Text='Шаг 1 из 3    ·    Жду нажатия    ·    STOP подтверждён'
       }
       'STEP Hold*' {
          $promptText.Text='Держи кнопку…'
          $helpText.Text='Плата видит XButton 2.'
          $statusText.Text='Шаг 2 из 3    ·    Проверяю удержание'
       }
       'STEP Release*' {
          $promptText.Text='Теперь отпусти XButton 2'
          $helpText.Text='Удержание подтверждено.'
          $statusText.Text='Шаг 3 из 3    ·    Жду отпускания'
       }
       'STEP Verify*' {
          $promptText.Text='Кнопка отпущена'
          $helpText.Text='Проверяю итоговое состояние платы.'
       }
       'PASS *' {
          $state.good=$true
          $promptText.Text='Проверка пройдена'
          $helpText.Text='Нажатие, удержание и отпускание подтверждены.'
          $statusText.Text='STOP подтверждён    ·    Окно закроется автоматически'
       }
     }
   }
   if ($probeProcess.HasExited) {
     $probeProcess.WaitForExit()
     if (!$state.good -or $probeProcess.ExitCode -ne 0) {
       $promptText.Text='Тест не завершён'
       $helpText.Text='Отпусти кнопку. Проверь подключение мыши.'
       $statusText.Text='Проверка остановлена'
     }
     $state.finished=[DateTime]::UtcNow
   }
 })
 $timer.Start()
 [void]$window.ShowDialog()
} finally {
 $timer.Stop()
 if (!$probeProcess.HasExited -and !$probeProcess.WaitForExit(300)) {$probeProcess.Kill(); $probeProcess.WaitForExit()}
 Get-Content -LiteralPath $err | Select-Object -First 3
}
if (!$state.good -or $probeProcess.ExitCode -ne 0) {throw 'Button test incomplete'}
