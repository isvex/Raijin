[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class AppearancePopupProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 public static IntPtr Owned(int pid,string cls){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(128);GetClassNameW(h,b,128);if(p==pid&&b.ToString()==cls){found=h;return false;}return true;},IntPtr.Zero);return found;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-appearance-popup-'+[guid]::NewGuid().ToString('N'))
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $script:data ('native-commands-'+$script:p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command timeout: $text"};Start-Sleep -Milliseconds 250}
function Snapshot{Cmd state;Get-Content (Join-Path $script:data native-popup-state.txt) -Raw}
function Gdi{Cmd state;[int]([regex]::Match((Get-Content (Join-Path $script:data native-settings-state.txt) -Raw),'gdi=(\d+)').Groups[1].Value)}
function Launch($private){
 $script:data=Join-Path $work $(if($private){'private'}else{'normal'});[void][IO.Directory]::CreateDirectory($script:data)
 $a=@('--data-dir',('"'+$script:data+'"'),'--test-open-file','--test-eager-home');if($private){$a+='--inprivate'}
 $script:p=Start-Process $NativeExe -ArgumentList $a -PassThru
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $script:data profile-checks.txt));$i++){Start-Sleep -Milliseconds 200}
 Check 'owned browser starts' ((Test-Path (Join-Path $script:data profile-checks.txt)) -and [AppearancePopupProbe]::Owned($script:p.Id,'RaijinNativeShell') -ne 0) "private=$private"
}
function Stop-Browser{if($script:p){Stop-NativeFixture $script:p $script:data;[void]$script:p.WaitForExit(15000);$script:p=$null}}
try{
 Launch $false
 Cmd 'popup:dark';$state=Snapshot;$popup=[AppearancePopupProbe]::Owned($p.Id,'RaijinPopup')
 $scale=[double]([regex]::Match($state,'scale=([\d.]+)').Groups[1].Value)
 $width=[int]([regex]::Match($state,'width=(\d+)').Groups[1].Value);$height=[int]([regex]::Match($state,'height=(\d+)').Groups[1].Value)
 Check 'new-tab dark mode popup uses compact dimensions and the installed fallback font' ($popup -ne 0 -and [Math]::Abs($width/$scale-338) -lt 1 -and [Math]::Abs($height/$scale-218) -lt 1 -and $state.Contains('titleFace=Segoe UI')) $state
 $r=[AppearancePopupProbe+R]::new();[void][AppearancePopupProbe]::GetWindowRect($popup,[ref]$r)
 $bmp=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($bmp)
 try{$dc=$g.GetHdc();try{[void][AppearancePopupProbe]::PrintWindow($popup,$dc,2)}finally{$g.ReleaseHdc($dc)};$bmp.Save([IO.Path]::ChangeExtension($Output,'popup.png'))}finally{$g.Dispose();$bmp.Dispose()}
 foreach($focus in 1,2,3){[void][AppearancePopupProbe]::PostMessageW($popup,0x100,[IntPtr]9,[IntPtr]::Zero);Start-Sleep -Milliseconds 150;$state=Snapshot;Check "Tab reaches popup focus $focus" ($state.Contains("focus=$focus;")) $state}
 Check 'Close receives keyboard focus' ($state.Contains('closeFocus=true')) $state
 [void][AppearancePopupProbe]::PostMessageW($popup,0x100,[IntPtr]13,[IntPtr]::Zero);Start-Sleep -Milliseconds 200
 Check 'Enter on Close dismisses popup' ((Snapshot).StartsWith('open=false')) 'owned WM_KEYDOWN'
 $before=Gdi
 foreach($i in 1..12){Cmd 'popup:dark';Cmd 'popup:close'}
 $after=Gdi;Check 'repeated popup paints release GDI objects' ($after -le $before+2) "before=$before after=$after"
 Cmd 'popup:dark';Cmd 'popup-press:1';$state=Snapshot
 Check 'Follow website persists the mode' ((Get-Content (Join-Path $data native-preferences.v1) -Raw).Contains("websiteMode=Website`n") -and $state.Contains('toggle=Follow website;on=true')) $state
 Cmd 'popup-press:1';$state=Snapshot
 Check 'disabling Follow website enables Dark mode' ($state.Contains('toggle=Dark mode;on=true') -and (Get-Content (Join-Path $data native-preferences.v1) -Raw).Contains("websiteMode=Dark`n")) $state
 Cmd 'popup-press:0';Cmd 'popup:close'
 # An unused loopback port gives a secure origin without contacting a public website or accepting any certificate.
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
 $origin="https://127.0.0.1:$port";Cmd "navigate-active:$origin/";Start-Sleep -Milliseconds 600;Cmd 'popup:dark';$state=Snapshot
 Check 'site exclusion stays editable while Dark mode is off' ($state.Contains('toggle=Dark mode;on=false') -and $state.Contains('toggle=Exclude this website;on=false;enabled=true')) $state
 Cmd 'popup-press:2';$saved=Get-Content (Join-Path $data native-preferences.v1) -Raw
 Check 'site exclusion saves only its exact origin' ($saved.Contains("darkException`t$origin`n")) $saved
 Cmd 'popup-press:3';Cmd state;$settings=Get-Content (Join-Path $data native-settings-state.txt) -Raw
 Check 'More settings opens the appearance card' ($settings.Contains('open=true;visible=true') -and $settings.Contains(';section=0;') -and (Snapshot).StartsWith('open=false')) $settings
 Stop-Browser
 Launch $true;Cmd 'popup:dark';Cmd 'popup-press:1';$state=Snapshot
 Check 'private appearance changes stay in memory' ($state.Contains('toggle=Follow website;on=true') -and !(Test-Path (Join-Path $data native-preferences.v1))) $state
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Disposable normal/private profiles; actual popup paint and font readback, owned-window keyboard messages, persisted mode and exact-origin exclusions, GDI resources and appearance-card navigation. No global keyboard input, personal profile access or public network fixture. Screenshot is a visual comparison aid, not proof of full WPF pixel parity.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
