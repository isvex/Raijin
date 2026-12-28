[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native website dark-mode modes and schedule (0.9.56+), as WPF AppearanceMode/ThemeSchedule: Follow Windows (default), Off,
# On, Scheduled (local clock, HH:mm) and Follow website. A fixture clock and Windows theme are set through the test-only
# command channel; re-evaluation is then driven through the real WM_TIMECHANGE / WM_SETTINGCHANGE paths. The page's
# prefers-color-scheme is read back through the owned controller. Owned windows and data only; no keys are sent.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeDarkWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeDarkWin {
 delegate bool Enum(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Enum f, IntPtr l);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, string l, uint flags, uint ms, out IntPtr r);
 public static IntPtr Control(IntPtr root, int id){ IntPtr found=IntPtr.Zero; EnumChildWindows(root,(h,l)=>{ if(GetDlgCtrlID(h)==id){found=h;return false;} return true; },IntPtr.Zero); return found; }
 public static string Text(IntPtr h){ var sb=new StringBuilder(64); SendText(h,0x000D,(IntPtr)64,sb); return sb.ToString(); }
 public static void ThemeChanged(IntPtr h){ IntPtr r; SendMessageTimeoutW(h,0x001A,IntPtr.Zero,"ImmersiveColorSet",2,5000,out r); } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null;$script:socket=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
function Cmd($v){$f=Join-Path $script:data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 600}
# 0.9.60+: a page dark by its own design (such as the dark new-tab page) is left as it is; it counts as dark.
function Dark{Cmd 'state';$l=@(Get-Content (Join-Path $script:data native-dark-state.txt));$m=@{};foreach($pair in $l[0] -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};$t0=($l|?{$_ -like 'tab=0;*'});$m.native=($t0 -match 'native=true');$m.tab0=([regex]::Match($t0,'override=([^;]+)').Groups[1].Value);if($m.native){$m.tab0=$m.dark};[pscustomobject]$m}
function Eval($js){$r=Cdp $script:socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true};$r.result.result.value}
function Media{Eval "matchMedia('(prefers-color-scheme: dark)').matches?'dark':matchMedia('(prefers-color-scheme: light)').matches?'light':'none'"}
function Launch($dir){
 $script:data=$dir;$debug=Free-Port;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 $script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$dir+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $target=$null;for($i=0;$i -lt 80 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|?{$_.type -eq 'page'}|Select-Object -First 1}catch{}}
 if(!$target){throw 'Owned page target unavailable.'}
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 for($i=0;$i -lt 60 -and (Eval 'document.readyState') -ne 'complete';$i++){Start-Sleep -Milliseconds 250};Start-Sleep 1
}
function Stop-Browser{if($script:socket){$script:socket.Dispose();$script:socket=$null};if($script:p){Stop-NativeFixture $script:p $script:data;[void]$script:p.WaitForExit(15000);$script:p=$null}}
function Prefs($mode,$from='20:00',$to='07:00'){"RaijinNativePreferences=9`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=$mode`ndarkFrom=$from`nlightFrom=$to`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`n"}
function New-Profile($name,$text){$d=Join-Path $work $name;[void][IO.Directory]::CreateDirectory($d);if($text){[IO.File]::WriteAllText((Join-Path $d native-preferences.v1),$text,[Text.UTF8Encoding]::new($false))};$d}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-dark-'+[guid]::NewGuid().ToString('N'))
try{
 # Follow Windows (the fresh default): the Windows app theme decides, re-read on the real theme-change message.
 Launch (New-Profile 'fresh' $null);Cmd 'dark-system:light';Cmd 'dark-clock:12:00';$d=Dark
 Check 'a fresh profile follows Windows: light Windows keeps pages light' ($d.mode -eq 'System' -and $d.darkening -eq 'true' -and $d.dark -eq 'false' -and $d.scheme -eq '1' -and $d.tab0 -eq 'false' -and (Media) -eq 'light') "$($d|ConvertTo-Json -Compress) media=$(Media)"
 Cmd 'dark-system:dark';$before=(Dark).dark;[NativeDarkWin]::ThemeChanged($script:p.MainWindowHandle);Start-Sleep -Milliseconds 800;$d=Dark
 Check 'a Windows theme change (WM_SETTINGCHANGE ImmersiveColorSet) darkens pages without a restart' ($before -eq 'false' -and $d.dark -eq 'true' -and $d.scheme -eq '2' -and $d.tab0 -eq 'true' -and (Media) -eq 'dark') "before=$before $($d|ConvertTo-Json -Compress) media=$(Media)"
 # The switch (menu, Ctrl+Shift+D, moon button share it): On <-> Off, saved as the mode.
 Cmd 'menu-command:6';$d=Dark;$saved=Get-Content (Join-Path $script:data native-preferences.v1) -Raw
 Check 'the switch turns Follow Windows off and saves Off' ($d.mode -eq 'Light' -and $d.dark -eq 'false' -and $d.tab0 -eq 'false' -and (Media) -eq 'light' -and $saved -match '^RaijinNativePreferences=16\n' -and $saved -match '\nwebsiteMode=Light\n') "$($d|ConvertTo-Json -Compress)"
 Cmd 'dark-system:light';Cmd 'menu-command:6';$d=Dark
 Check 'the switch turns it on regardless of Windows' ($d.mode -eq 'Dark' -and $d.dark -eq 'true' -and $d.tab0 -eq 'true' -and (Media) -eq 'dark') "$($d|ConvertTo-Json -Compress)"
 Stop-Browser
 # Scheduled 22:15 -> 06:45 (overnight), on the fixture clock through WM_TIMECHANGE.
 Launch (New-Profile 'scheduled' (Prefs 'Scheduled' '22:15' '06:45'));$seen=@()
 foreach($t in '22:14','22:15','23:59','00:00','06:44','06:45','12:00'){Cmd "dark-clock:$t";$d=Dark;$seen+="$t=$($d.dark)/$($d.tab0)"}
 Check 'the overnight schedule darkens from dark-begins up to light-begins, by the local clock' (($seen -join ' ') -eq '22:14=false/false 22:15=true/true 23:59=true/true 00:00=true/true 06:44=true/true 06:45=false/false 12:00=false/false') ($seen -join ' ')
 Cmd 'dark-clock:22:30';Cmd 'settings';$d=Dark
 $combo=[NativeDarkWin]::Control($script:p.MainWindowHandle,116);$from=[NativeDarkWin]::Control($script:p.MainWindowHandle,130);$to=[NativeDarkWin]::Control($script:p.MainWindowHandle,131)
 $sel=[int64][NativeDarkWin]::SendMessageW($combo,0x0147,[IntPtr]::Zero,[IntPtr]::Zero);$count=[int64][NativeDarkWin]::SendMessageW($combo,0x0146,[IntPtr]::Zero,[IntPtr]::Zero)
 $page=@{};foreach($pair in (Get-Content (Join-Path $script:data native-settings-state.txt) -Raw).Trim() -split ';'){$k,$v=$pair -split '=',2;$page[$k]=$v}
 Check 'Settings shows the five modes, the saved mode and both schedule times, all inside the page' ($combo -ne 0 -and $count -eq 5 -and $sel -eq 3 -and [NativeDarkWin]::Text($from) -eq '22:15' -and [NativeDarkWin]::Text($to) -eq '06:45' -and $page.controls -eq '117' -and $page.controlsFit -eq 'true' -and $d.dark -eq 'true') "count=$count sel=$sel from=$([NativeDarkWin]::Text($from)) to=$([NativeDarkWin]::Text($to)) controls=$($page.controls) fit=$($page.controlsFit)"
 Stop-Browser
 # Follow website: no darkening and the engine's Auto colour scheme.
 Launch (New-Profile 'website' (Prefs 'Website'));Cmd 'dark-system:dark';[NativeDarkWin]::ThemeChanged($script:p.MainWindowHandle);Start-Sleep -Milliseconds 800;$d=Dark
 Check 'Follow website never darkens and leaves the colour scheme to the page (Auto)' ($d.mode -eq 'Website' -and $d.darkening -eq 'false' -and $d.dark -eq 'false' -and $d.scheme -eq '0' -and $d.tab0 -eq 'false') "$($d|ConvertTo-Json -Compress)"
 Stop-Browser
 # Older files keep their switch; startup never rewrites them.
 $old="RaijinNativePreferences=8`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=true`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`n"
 $dir=New-Profile 'format8' $old;$hash=(Get-FileHash (Join-Path $dir native-preferences.v1)).Hash;Launch $dir;Cmd 'dark-system:light';Cmd 'dark-clock:12:00';$d=Dark;Stop-Browser
 Check 'a format-8 file with dark mode on loads as On and is not rewritten' ($d.mode -eq 'Dark' -and $d.dark -eq 'true' -and (Get-FileHash (Join-Path $dir native-preferences.v1)).Hash -eq $hash) "$($d|ConvertTo-Json -Compress)"
 # A schedule with equal times is refused before any browser state is created.
 $dir=New-Profile 'equal' (Prefs 'Scheduled' '07:00' '07:00');$bad=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$dir+'"'),'--test-open-file','--test-eager-home') -PassThru
 if(!$bad.WaitForExit(10000)){Stop-NativeFixture $bad $dir;throw 'Equal-time schedule did not refuse promptly.'}
 Check 'a saved schedule with equal times refuses startup and keeps the file' ($bad.ExitCode -eq 2 -and !(Test-Path (Join-Path $dir WebView2))) "exit=$($bad.ExitCode)"
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data. Clock and Windows theme are fixture values set through the test-only command channel; re-evaluation goes through real WM_TIMECHANGE/WM_SETTINGCHANGE messages. The live minute timer, sleep/resume and the Settings Apply button (foreground-gated) are not driven here.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
