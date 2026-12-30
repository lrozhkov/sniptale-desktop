param(
  [Parameter(Mandatory = $true)][string] $Msi,
  [Parameter(Mandatory = $true)][string] $MsiSha256,
  [Parameter(Mandatory = $true)][string] $ExpectedExeSha256,
  [Parameter(Mandatory = $true)][string] $ExpectedManifestSha256,
  [string] $Output = "e2e-out"
)
$ErrorActionPreference = "Stop"
$outputPath = [IO.Path]::GetFullPath($Output)
New-Item -ItemType Directory -Force -Path $outputPath, "$outputPath/logs", "$outputPath/screenshots", "$outputPath/recordings" | Out-Null
$tests = [Collections.Generic.List[object]]::new()
$directory = Join-Path $env:LOCALAPPDATA "Sniptale/NativeAgent"
$installed = Join-Path $directory "sniptale-native-agent.exe"
$exports = Join-Path $env:USERPROFILE "Pictures/SniptaleAlphaProof"
New-Item -ItemType Directory -Force -Path $exports | Out-Null
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class AlphaUi {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  public delegate bool EnumCallback(IntPtr w, IntPtr p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, UIntPtr p, IntPtr l);
  [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW")] private static extern IntPtr SendMessageTimeout(IntPtr w, uint m, UIntPtr p, IntPtr l, uint flags, uint timeout, out UIntPtr result);
  public static IntPtr MenuHandle(IntPtr popup) {
    UIntPtr result;
    if (SendMessageTimeout(popup,0x01e1,UIntPtr.Zero,IntPtr.Zero,0x0022,1000,out result)==IntPtr.Zero) return IntPtr.Zero;
    return new IntPtr(unchecked((long)result.ToUInt64()));
  }
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] public static extern uint GetMenuState(IntPtr m,uint i,uint f);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr m,uint i,StringBuilder s,int c,uint f);
  [DllImport("user32.dll")] public static extern bool GetMenuItemRect(IntPtr w,IntPtr m,uint i,out Rect r);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumCallback c,IntPtr p);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr w,StringBuilder s,int c);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w,out Rect r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
  public static IntPtr RightmostMenu() {
    IntPtr found=IntPtr.Zero; int x=-100000;
    EnumWindows((w,p)=>{var s=new StringBuilder(128);GetClassName(w,s,128);Rect r;
      if(s.ToString()=="#32768" && IsWindowVisible(w) && GetWindowRect(w,out r) && r.Left>x){x=r.Left;found=w;}return true;},IntPtr.Zero);
    return found;
  }
}
'@

function Add-Test([string] $Name, [scriptblock] $Body) {
  $watch = [Diagnostics.Stopwatch]::StartNew()
  try {
    & $Body | Out-Null
    $status = "pass"; $detail = "release scenario passed"
  } catch {
    $status = "fail"
    $category = $_.Exception.Message
    if ($category -notmatch '^[A-Za-z0-9 ._-]{1,160}$') { $category = $_.Exception.GetType().Name }
    $detail = "release scenario failed: $category"
  }
  $tests.Add([ordered]@{ name = $Name; status = $status; duration_ms = [int]$watch.ElapsedMilliseconds; detail = $detail })
  Write-Output "[release-progress] $Name $status"
  [IO.File]::AppendAllText("$outputPath/logs/progress.log", "$Name $status`n")
}
function Wait-For(
  [scriptblock] $Probe, [int] $Seconds = 30,
  [scriptblock] $Now = { [Diagnostics.Stopwatch]::GetTimestamp() / [Diagnostics.Stopwatch]::Frequency },
  [scriptblock] $Delay = { Start-Sleep -Milliseconds 500 }
) {
  $deadline = (& $Now) + $Seconds
  do { $value = & $Probe; if ($value) { return $value }; & $Delay } while ((& $Now) -lt $deadline)
  throw "release condition timed out"
}
function Screenshot([string] $Name) {
  $bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bitmap = [Drawing.Bitmap]::new($bounds.Width,$bounds.Height)
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  try { $graphics.CopyFromScreen($bounds.Left,$bounds.Top,0,0,$bounds.Size); $bitmap.Save("$outputPath/screenshots/$Name.png") }
  finally { $graphics.Dispose(); $bitmap.Dispose() }
}
function Read-TrayMenuItem {
  $popup = [AlphaUi]::RightmostMenu()
  if ($popup -eq [IntPtr]::Zero) { return }
  $menu = [AlphaUi]::MenuHandle($popup)
  if ($menu -eq [IntPtr]::Zero) { return }
  for ($i=0; $i -lt [AlphaUi]::GetMenuItemCount($menu); $i++) {
    $text = [Text.StringBuilder]::new(512)
    [void][AlphaUi]::GetMenuString($menu,$i,$text,512,0x400)
    @{ Label=($text.ToString().Replace('&','') -split "`t")[0]; Menu=$menu; Index=$i }
  }
}
function Wait-TrayMenuItem(
  [string] $Label, [scriptblock] $Read = { Read-TrayMenuItem }, [int] $Seconds = 30,
  [scriptblock] $Now = { [Diagnostics.Stopwatch]::GetTimestamp() / [Diagnostics.Stopwatch]::Frequency },
  [scriptblock] $Delay = { Start-Sleep -Milliseconds 500 }
) {
  Wait-For -Probe {
    $entries = @(& $Read | Where-Object { $_.Label -eq $Label })
    if ($entries.Count -gt 1) { throw "ambiguous tray menu item" }
    if ($entries.Count -eq 1) { $entries[0] }
  } -Seconds $Seconds -Now $Now -Delay $Delay
}
function Close-TrayMenu(
  [scriptblock] $Read = { [AlphaUi]::RightmostMenu() -eq [IntPtr]::Zero },
  [scriptblock] $Cancel = {
    $owner = [AlphaUi]::FindWindow("SniptaleTrayCommandSource",$null)
    if ($owner -eq [IntPtr]::Zero) { throw "tray menu owner unavailable" }
    # WM_CANCELMODE cancels the owner's menu without sending keys to the foreground window.
    if (-not [AlphaUi]::PostMessage($owner,0x001f,[UIntPtr]::Zero,[IntPtr]::Zero)) { throw "tray menu cancellation failed" }
  },
  [int] $Seconds = 30,
  [scriptblock] $Now = { [Diagnostics.Stopwatch]::GetTimestamp() / [Diagnostics.Stopwatch]::Frequency },
  [scriptblock] $Delay = { Start-Sleep -Milliseconds 500 }
) {
  if (& $Read) { return }
  & $Cancel
  Wait-For -Probe $Read -Seconds $Seconds -Now $Now -Delay $Delay | Out-Null
}
function Tray([string[]] $Labels, [switch] $ProbeOnly) {
  Close-TrayMenu
  $window = Wait-For { [AlphaUi]::FindWindow("SniptaleTrayCommandSource",$null) -ne [IntPtr]::Zero }
  $window = [AlphaUi]::FindWindow("SniptaleTrayCommandSource",$null)
  [AlphaUi]::SetCursorPos(600,350) | Out-Null
  [AlphaUi]::PostMessage($window,0x8001,[UIntPtr]::Zero,[IntPtr]((1 -shl 16) -bor 0x007b)) | Out-Null
  foreach ($label in $Labels) {
    try { $entry = Wait-TrayMenuItem $label }
    catch { Screenshot "missing-menu"; throw }
    $rect = [AlphaUi+Rect]::new()
    if (-not [AlphaUi]::GetMenuItemRect([IntPtr]::Zero,$entry.Menu,$entry.Index,[ref]$rect)) { throw "menu geometry unavailable" }
    [AlphaUi]::SetCursorPos([int](($rect.Left+$rect.Right)/2),[int](($rect.Top+$rect.Bottom)/2)) | Out-Null
    if ($label -eq $Labels[-1]) {
      $disabled = ([AlphaUi]::GetMenuState($entry.Menu,$entry.Index,0x400) -band 3) -ne 0
      if ($ProbeOnly) { Close-TrayMenu; return (-not $disabled) }
      if ($disabled) { Screenshot "disabled-menu"; throw "menu action disabled" }
      [AlphaUi]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
      [AlphaUi]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
      Wait-For { [AlphaUi]::RightmostMenu() -eq [IntPtr]::Zero } | Out-Null
    }
  }
}
function Window([string] $Name) {
  Wait-For {
    [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
      [System.Windows.Automation.TreeScope]::Children,
      [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$Name))
  }
}
function Button($Parent,[string] $Name) {
  $element=Wait-For {
    $candidate=$Parent.FindFirst([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$Name))
    if ($candidate -and $candidate.Current.IsEnabled) { $candidate }
  }
  $invoke=[System.Windows.Automation.InvokePattern]$element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
  $invoke.Invoke()
}
function Folder-Selected($Picker,[string] $Leaf) {
  $edits=$Picker.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit))
  foreach ($edit in $edits) {
    $pattern=$null
    if ($edit.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$pattern) -and ([System.Windows.Automation.ValuePattern]$pattern).Current.Value -eq $Leaf) { return $true }
  }
  return $false
}
function Window-Hidden($Element) {
  try { return $Element.Current.IsOffscreen }
  catch [System.Windows.Automation.ElementNotAvailableException] { return $true }
}
function Stop-Agent {
  Get-Process sniptale-native-agent -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 2
}
function Start-Agent {
  $process = Start-Process $installed -PassThru
  Start-Sleep -Seconds 2
  if ($process.HasExited) { throw "resident exited before tray startup" }
}
function Msi([string] $Operation) {
  $process=Start-Process msiexec.exe -ArgumentList @($Operation,"`"$Msi`"","/qn","/norestart","/l*v","`"$outputPath/logs/msi-$($Operation.Trim('/')).log`"") -Wait -PassThru
  if ($process.ExitCode -notin @(0,1641,3010)) { throw "MSI operation failed" }
}

function Assert-RecordedAvTimeline($Streams) {
  $videoStreams = @($Streams | Where-Object { $_.codec_type -eq "video" })
  $audioStreams = @($Streams | Where-Object { $_.codec_type -eq "audio" })
  if ($videoStreams.Count -ne 1 -or $audioStreams.Count -ne 1) { throw "recorded MP4 stream inventory mismatch" }
  $videoDuration = [double]$videoStreams[0].duration
  $audioDuration = [double]$audioStreams[0].duration
  if ([double]::IsNaN($videoDuration) -or [double]::IsInfinity($videoDuration) -or [double]::IsNaN($audioDuration) -or [double]::IsInfinity($audioDuration) -or $videoDuration -lt 5 -or $audioDuration -lt 5 -or [Math]::Abs($videoDuration - $audioDuration) -gt 1) { throw "recorded audio video duration mismatch" }
}

function Test-RecordedAvTimelinePolicy {
  foreach ($pair in @(@(5,5),@(15,16),@(30,29.5))) {
    Assert-RecordedAvTimeline @(@{codec_type="video";duration=$pair[0]},@{codec_type="audio";duration=$pair[1]})
  }
  foreach ($pair in @(@(4,5),@(5,4),@(15,16.01),@(50.97,30.19),@([double]::NaN,15),@(15,[double]::PositiveInfinity),@([double]::NegativeInfinity,15),@(15,[double]::NaN))) {
    $accepted=$false
    try { Assert-RecordedAvTimeline @(@{codec_type="video";duration=$pair[0]},@{codec_type="audio";duration=$pair[1]}); $accepted=$true } catch { $accepted = $false }
    if ($accepted) { throw "recording duration rejection proof failed" }
  }
  foreach ($streams in @(@(@{codec_type="video";duration=15}),@(@{codec_type="video";duration=15},@{codec_type="video";duration=15},@{codec_type="audio";duration=15}))) {
    $accepted=$false
    try { Assert-RecordedAvTimeline $streams; $accepted=$true } catch { $accepted = $false }
    if ($accepted) { throw "recording stream inventory rejection proof failed" }
  }
}

function Test-TrayMenuPolicy {
  $clock = [ref]0.0
  $now = { $clock.Value }.GetNewClosure()
  $delay = { $clock.Value += 0.5 }.GetNewClosure()
  $attempt = [ref]0
  $read = {
    $attempt.Value++
    if ($attempt.Value -eq 2) { @{Label="Video";Menu=1;Index=0} }
    if ($attempt.Value -ge 3) { @{Label="Pause";Menu=2;Index=4} }
  }.GetNewClosure()
  $entry = Wait-TrayMenuItem -Label "Pause" -Read $read -Seconds 3 -Now $now -Delay $delay
  if ($attempt.Value -ne 3 -or $entry.Menu -ne 2 -or $entry.Index -ne 4) { throw "delayed tray menu proof failed" }
  $rejected = $false
  try { Wait-TrayMenuItem -Label "Stop" -Read { } -Seconds 0 -Now $now -Delay $delay | Out-Null } catch { $rejected = $_.Exception.Message -eq "release condition timed out" }
  if (-not $rejected) { throw "missing tray menu rejection proof failed" }
  $rejected = $false
  try { Wait-TrayMenuItem -Label "Stop" -Read { @{Label="Stop"}; @{Label="Stop"} } -Seconds 0 -Now $now -Delay $delay | Out-Null } catch { $rejected = $_.Exception.Message -eq "ambiguous tray menu item" }
  if (-not $rejected) { throw "ambiguous tray menu rejection proof failed" }
  $clock.Value = 0.0
  $attempt.Value = 0
  $neverReady = { $attempt.Value++; $false }.GetNewClosure()
  $rejected = $false
  try { Wait-For -Probe $neverReady -Seconds 3 -Now $now -Delay $delay | Out-Null } catch { $rejected = $_.Exception.Message -eq "release condition timed out" }
  if (-not $rejected -or $attempt.Value -ne 6 -or $clock.Value -ne 3) { throw "bounded wait timeout proof failed" }
  $closed = [ref]$false
  $cancelCount = [ref]0
  $readClosed = { $closed.Value }.GetNewClosure()
  $cancelMenu = { $cancelCount.Value++; $closed.Value = $true }.GetNewClosure()
  Close-TrayMenu -Read $readClosed -Cancel $cancelMenu
  if (-not $closed.Value -or $cancelCount.Value -ne 1) { throw "addressed menu cancellation proof failed" }
  Close-TrayMenu -Read { $true } -Cancel { throw "closed menu must not receive cancellation" }
  $rejected = $false
  try { Close-TrayMenu -Read { $false } -Cancel { throw "tray menu cancellation failed" } } catch { $rejected = $_.Exception.Message -eq "tray menu cancellation failed" }
  if (-not $rejected) { throw "failed menu cancellation rejection proof failed" }
  $clock.Value = 0.0
  $cancelCount.Value = 0
  $cancelPersistent = { $cancelCount.Value++ }.GetNewClosure()
  $rejected = $false
  try { Close-TrayMenu -Read { $false } -Cancel $cancelPersistent -Seconds 3 -Now $now -Delay $delay } catch { $rejected = $_.Exception.Message -eq "release condition timed out" }
  if (-not $rejected -or $cancelCount.Value -ne 1 -or $clock.Value -ne 3) { throw "persistent menu timeout proof failed" }
}

Test-TrayMenuPolicy
Test-RecordedAvTimelinePolicy

Add-Test "network-isolation" {
  $client=[Net.Sockets.TcpClient]::new()
  try { try { $null=$client.ConnectAsync("1.1.1.1",443).Wait(3000) } catch [AggregateException] { Write-Verbose 'Isolated guest refused the network probe.' }; if ($client.Connected) { throw "guest egress available" } } finally { $client.Dispose() }
}
Add-Test "clean-install" {
  if ((Test-Path $installed) -or (Test-Path "$directory/local-profile.json") -or (Test-Path "$directory/dev-local-browser-trust.json")) { throw "guest is not clean" }
  if ((Get-FileHash $Msi -Algorithm SHA256).Hash.ToLowerInvariant() -ne $MsiSha256) { throw "MSI hash mismatch" }
  Msi "/i"
  if ((Get-FileHash $installed -Algorithm SHA256).Hash.ToLowerInvariant() -ne $ExpectedExeSha256) { throw "installed EXE hash mismatch" }
  if ((Get-FileHash "$directory/native-host.json" -Algorithm SHA256).Hash.ToLowerInvariant() -ne $ExpectedManifestSha256) { throw "installed manifest hash mismatch" }
  if ((Get-AuthenticodeSignature $installed).Status -ne "NotSigned") { throw "alpha signature policy mismatch" }
  $repair = & $installed --repair-registration | ConvertFrom-Json
  if (@($repair.issues | Where-Object { $_.category -eq "binary-signature" }).Count -ne 0) { throw "alpha startup still blocks unsigned Manual operations" }
  $version = & $installed --version-json | ConvertFrom-Json
  if (-not $version.platformKind) { throw "installed version JSON unavailable" }
  $autostart = (Get-ItemProperty "HKCU:/Software/Microsoft/Windows/CurrentVersion/Run").SniptaleNativeAgent
  if (-not $autostart -or $autostart.Contains("--native-host")) { throw "resident autostart registration invalid" }
  foreach ($browser in @("Google/Chrome","Microsoft/Edge","Chromium")) {
    if (-not (Test-Path "HKCU:/Software/$browser/NativeMessagingHosts/com.sniptale.dev.native_host")) { throw "host registration missing" }
  }
  if (Test-Path "$directory/dev-local-browser-trust.json") { throw "unexpected trust marker" }
}
Add-Test "first-run" {
  Start-Agent
  Tray @("Settings$([char]0x2026)")
  $settings=Window "Sniptale Settings"
  Button $settings "Capture"
  Button $settings "Change folder$([char]0x2026)"
  Screenshot "manual-folder-opened"
  $picker = Window "Select Folder"
  [AlphaUi]::SetForegroundWindow([IntPtr]$picker.Current.NativeWindowHandle) | Out-Null
  $picker.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait("%d")
  [System.Windows.Forms.SendKeys]::SendWait($exports)
  [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
  Wait-For { Folder-Selected $picker ([IO.Path]::GetFileName($exports)) } | Out-Null
  Screenshot "manual-folder-entered"
  Button $picker "Select Folder"
  Screenshot "first-run-settings"
  Button $settings "Apply"
  $browserProfile=Wait-For {
    if (Test-Path "$directory/local-profile.json") {
      $value = Get-Content "$directory/local-profile.json" -Raw | ConvertFrom-Json
      if ($value.operatingMode -eq "manual" -and $value.manualProfile.destination.path -eq $exports) { $value }
    }
  }
  if ($browserProfile.operatingMode -ne "manual" -or $browserProfile.manualProfile.destination.path -ne $exports) { throw "first-run UI did not persist Manual destination" }
  Wait-For {
    $settings.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,"No pending changes"))
  } | Out-Null
  [AlphaUi]::PostMessage([IntPtr]$settings.Current.NativeWindowHandle,0x0010,[UIntPtr]::Zero,[IntPtr]::Zero) | Out-Null
  Wait-For { Window-Hidden $settings } | Out-Null
}
Add-Test "capture" {
  Tray @("Screenshot","Current screen")
  $png=Wait-For { Get-ChildItem $exports -Filter *.png | Select-Object -First 1 }
  $image=[Drawing.Image]::FromFile($png.FullName)
  try { if ($image.Width -lt 100 -or $image.Height -lt 100) { throw "invalid captured PNG" } } finally { $image.Dispose() }
  Copy-Item $png.FullName "$outputPath/screenshots/product.png"
}
Add-Test "recording" {
  # Mixed is the real first-run default. The lab supplies synthetic microphone PCM; keep a
  # synthetic render source alive through finalization so both WASAPI inputs have real packets.
  $tone = Join-Path $env:TEMP "sniptale-alpha-tone.wav"
  $decoded = Join-Path $env:TEMP "sniptale-alpha-decoded.pcm"
  & ffmpeg.exe -nostdin -v error -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=90" -ac 2 -c:a pcm_s16le -y $tone
  if ($LASTEXITCODE -ne 0) { throw "synthetic audio fixture generation failed" }
  $player = [Media.SoundPlayer]::new($tone)
  try {
    $player.Load()
    $player.PlayLooping()
    Start-Sleep -Seconds 2
    Tray @("Video","Start current screen")
    # Pause becomes enabled only after the resident reports Recording, following codec/source setup.
    Wait-For { Tray @("Video","Pause") -ProbeOnly } 90 | Out-Null
    Start-Sleep -Seconds 12
    Screenshot "recording-active"
    Tray @("Video","Stop")
    $mp4=Wait-For { Get-ChildItem $exports -Filter *.mp4 | Select-Object -First 1 } 60
    Copy-Item $mp4.FullName "$outputPath/recordings/product.mp4"
    $bytes=[IO.File]::ReadAllBytes($mp4.FullName)
    if ($bytes.Length -lt 4096 -or [Text.Encoding]::ASCII.GetString($bytes,4,4) -ne "ftyp" -or [Text.Encoding]::ASCII.GetString($bytes) -notmatch 'moov') { throw "MP4 did not finalize" }
    $metadata = & ffprobe.exe -v error -show_streams -show_format -of json $mp4.FullName | ConvertFrom-Json
    $recordedMetadata=@{ streams=@($metadata.streams | Select-Object codec_type,codec_name,duration,start_time,time_base,nb_frames,sample_rate); formatDuration=$metadata.format.duration }
    [IO.File]::WriteAllText("$outputPath/logs/recording-metadata.log",($recordedMetadata|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
    if ($LASTEXITCODE -ne 0 -or [double]$metadata.format.duration -lt 5 -or @($metadata.streams | Where-Object { $_.codec_type -eq "video" -and $_.width -ge 100 -and $_.height -ge 100 }).Count -eq 0) { throw "recorded MP4 has no valid video stream" }
    if (@($metadata.streams | Where-Object { $_.codec_type -eq "audio" -and [double]$_.duration -ge 5 }).Count -eq 0) { throw "recorded MP4 has no valid audio stream" }
    Assert-RecordedAvTimeline $metadata.streams
    & ffmpeg.exe -nostdin -v error -i $mp4.FullName -map 0:v:0 -f null - 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "recorded MP4 cannot be decoded" }
    & ffmpeg.exe -nostdin -v error -i $mp4.FullName -map 0:a:0 -t 5 -f s16le -y $decoded
    if ($LASTEXITCODE -ne 0 -or (Get-Item $decoded).Length -lt 96000) { throw "recorded audio cannot be decoded" }
    $stream = [IO.File]::OpenRead($decoded)
    try {
      $sample = [byte[]]::new(262144)
      $count = $stream.Read($sample,0,$sample.Length)
      $nonZero = 0
      for ($index=0; $index -lt $count; $index++) { if ($sample[$index] -ne 0) { $nonZero++ } }
      if ($nonZero -lt 64) { throw "recorded mixed audio is silent" }
    } finally { $stream.Dispose() }
  } finally {
    $player.Stop()
    $player.Dispose()
    Remove-Item $tone,$decoded -ErrorAction SilentlyContinue
  }
}
Add-Test "restart" {
  $before=(Get-FileHash "$directory/local-profile.json" -Algorithm SHA256).Hash
  Stop-Agent
  Start-Agent
  Tray @("Settings$([char]0x2026)")
  $restartedSettings=Window "Sniptale Settings"
  Button $restartedSettings "Capture"
  Screenshot "restarted-settings"
  [AlphaUi]::SetForegroundWindow([IntPtr]$restartedSettings.Current.NativeWindowHandle) | Out-Null
  $restartedSettings.SetFocus()
  [AlphaUi]::PostMessage([IntPtr]$restartedSettings.Current.NativeWindowHandle,0x0010,[UIntPtr]::Zero,[IntPtr]::Zero) | Out-Null
  Wait-For { Window-Hidden $restartedSettings } | Out-Null
  if ((Get-FileHash "$directory/local-profile.json" -Algorithm SHA256).Hash -ne $before) { throw "restart or close changed user settings" }
  if (Test-Path "$directory/dev-local-browser-trust.json") { throw "unexpected dev trust after restart" }
}
Add-Test "uninstall" {
  Stop-Agent
  $published=@(Get-ChildItem $exports -File | ForEach-Object { @{ name=$_.Name; hash=(Get-FileHash $_.FullName -Algorithm SHA256).Hash } })
  if ($published.Count -lt 2) { throw "published assets unavailable" }
  Msi "/x"
  if (Test-Path $installed) { throw "executable remains after uninstall" }
  if (Get-ItemProperty "HKCU:/Software/Microsoft/Windows/CurrentVersion/Run" -Name SniptaleNativeAgent -ErrorAction SilentlyContinue) { throw "autostart remains after uninstall" }
  foreach ($name in @("pipe-secret.json","trusted-connections.json","dev-local-browser-trust.json")) {
    if (Test-Path (Join-Path $directory $name)) { throw "private authorization state remains" }
  }
  foreach ($browser in @("Google/Chrome","Microsoft/Edge","Chromium")) {
    if (Test-Path "HKCU:/Software/$browser/NativeMessagingHosts/com.sniptale.dev.native_host") { throw "registration remains" }
  }
  foreach ($asset in $published) { if ((Get-FileHash (Join-Path $exports $asset.name) -Algorithm SHA256).Hash -ne $asset.hash) { throw "published asset changed" } }
}
$agentLogs = Join-Path $directory "logs"
Get-ChildItem $agentLogs -File -ErrorAction SilentlyContinue | ForEach-Object {
  Copy-Item $_.FullName "$outputPath/logs/agent-$($_.Name)" -Force
}
Get-ChildItem "$outputPath/logs" -File | Where-Object { $_.Extension -ne ".jsonl" } | ForEach-Object {
  $text = Get-Content $_.FullName -Raw
  [IO.File]::WriteAllText($_.FullName, $text, [Text.UTF8Encoding]::new($false))
}
$artifactNames=@(Get-ChildItem -LiteralPath $outputPath -Recurse -File | Where-Object { $_.Name -ne "result.json" } | ForEach-Object { $_.Name })
$value=[ordered]@{ schema_version=1; lane="windows-11"; tests=@($tests); environment=@{ build=[Environment]::OSVersion.Version.ToString(); devLocalTrust=$false }; artifacts=$artifactNames }
[IO.File]::WriteAllText("$outputPath/result.json",($value | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
if (@($tests | Where-Object { $_.status -ne "pass" }).Count -gt 0) { exit 1 }
