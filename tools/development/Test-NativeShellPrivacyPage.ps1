[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class PrivacyPageProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 public static IntPtr Owned(int pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(128);GetClassNameW(h,b,128);if(p==pid&&b.ToString()=="RaijinNativeShell"){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Control(IntPtr root,int id){IntPtr found=IntPtr.Zero;EnumChildWindows(root,(h,l)=>{if(GetDlgCtrlID(h)==id){found=h;return false;}return true;},IntPtr.Zero);return found;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$main=[IntPtr]::Zero
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-privacy-page-'+[guid]::NewGuid().ToString('N'))
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $script:data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Fixture timeout: $text"};Start-Sleep -Milliseconds 250}
function Page-State{Cmd state;Get-Content (Join-Path $script:data native-settings-state.txt) -Raw}
function Click($id){$h=[PrivacyPageProbe]::Control($script:main,$id);if($h -eq 0){throw "Missing control $id"};[void][PrivacyPageProbe]::SendMessageW($h,0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 200}
function Select-Choice($id,$choice){$h=[PrivacyPageProbe]::Control($script:main,$id);[void][PrivacyPageProbe]::SendMessageW($h,0x14E,[IntPtr]$choice,[IntPtr]::Zero);[void][PrivacyPageProbe]::SendMessageW([PrivacyPageProbe]::GetParent($h),0x111,[IntPtr](0x10000+$id),$h);Start-Sleep -Milliseconds 200}
function Prefs{Get-Content (Join-Path $script:data native-preferences.v1) -Raw}
function Capture($tag){$r=[PrivacyPageProbe+R]::new();[void][PrivacyPageProbe]::GetWindowRect($script:main,[ref]$r);$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][PrivacyPageProbe]::PrintWindow($script:main,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save([IO.Path]::ChangeExtension($Output,$tag+'.png'))}finally{$g.Dispose();$b.Dispose()}}
function Launch($private){$script:data=Join-Path $work $(if($private){'private'}else{'normal'});[void][IO.Directory]::CreateDirectory($script:data);$args=@('--data-dir',('"'+$script:data+'"'),'--test-open-file','--test-eager-home');if($private){$args+='--inprivate'};$script:p=Start-Process $NativeExe -ArgumentList $args -PassThru;for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $script:data profile-checks.txt));$i++){Start-Sleep -Milliseconds 150};$script:main=[PrivacyPageProbe]::Owned($script:p.Id);if(!$script:main){throw 'Owned browser unavailable.'}}
function Stop-Browser{if($script:p){Stop-NativeFixture $script:p $script:data;[void]$script:p.WaitForExit(15000);$script:p=$null}}
try{
 Launch $false
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();Cmd "navigate-active:https://127.0.0.1:$port/";Start-Sleep -Milliseconds 500
 Cmd privacy-page;$page=Page-State;Capture top
 $appLinks=[PrivacyPageProbe]::Control($main,528)
 # 36 controls since Secure DNS (heading, choice, custom address, note, strict box; ADR 0092)
 Check 'privacy opens in its own native tab with all controls fitting' ($page.Contains('page=privacy') -and $page.Contains('coreNull=true') -and $page.Contains('controls=36;controlsFit=true') -and [PrivacyPageProbe]::IsWindowEnabled($appLinks)) $page
 Check 'native security boundaries remain enforced' (![PrivacyPageProbe]::IsWindowEnabled([PrivacyPageProbe]::Control($main,507)) -and ![PrivacyPageProbe]::IsWindowEnabled([PrivacyPageProbe]::Control($main,516))) 'third-party permission block and HTTP warning controls disabled'
 Click 511;Click 512;Select-Choice 514 3;$saved=Prefs
 Check 'startup choices save immediately without Apply' ($saved.Contains("clearSiteOnStartup=true`n") -and $saved.Contains("clearCacheOnStartup=true`n") -and $saved.Contains("historyDays=30`n")) $saved
 Select-Choice 501 1;Click 503;$saved=Prefs
 Check 'tracking and HTTPS settings save immediately' ($saved.Contains("strictTracking=true`n") -and $saved.Contains("httpsFirst=false`n")) $saved
 Cmd state;$startup=Get-Content (Join-Path $data "native-startup-privacy-$($p.Id).txt") -Raw
 Check 'changing startup settings never clears the current session' ($startup.Contains('phase=Done;operations=0')) $startup
 Cmd 'settings-scroll:2147483647';$bottom=Page-State;Capture bottom
 Check 'privacy page scrolls to its bounded bottom' ([int]([regex]::Match($bottom,'offset=(\d+)').Groups[1].Value) -gt 0 -and $bottom.Contains('controlsFit=true')) $bottom
 Click 526;Cmd state;$popup=Get-Content (Join-Path $data native-popup-state.txt) -Raw
 Check 'privacy still opens Raijin Bolt with its one switch' ($popup.Contains('open=true;kind=shield') -and $popup -match 'toggle=Raijin Bolt is on;on=true;enabled=true' -and $popup -notmatch 'Allow pop-ups') $popup
 Cmd 'popup:close';Cmd 'popup:dark';Cmd 'popup-press:2';Cmd 'popup:close';Cmd privacy-page
 Click 508;$darkControl=[PrivacyPageProbe]::Control($main,108)
 Check 'site permission navigation retains the exact site dark-mode exclusion' ([PrivacyPageProbe]::IsWindowEnabled($darkControl) -and [int64][PrivacyPageProbe]::SendMessageW($darkControl,0xF0,[IntPtr]::Zero,[IntPtr]::Zero) -eq 0) 'the hidden Appearance form stays synchronized with the captured origin'
 Cmd privacy-page
 Cmd settings;Cmd 'settings-page:0';$settings=Page-State # Appearance holds control 116
 Check 'Settings and privacy keep separate tabs' ($settings.Contains('page=settings') -and [PrivacyPageProbe]::IsWindowVisible([PrivacyPageProbe]::Control($main,116)) -and [PrivacyPageProbe]::Control($main,501) -ne 0 -and [PrivacyPageProbe]::Control($main,116) -ne 0) $settings
 Cmd privacy-page;$again=Page-State
 Check 'reopening privacy reuses its original tab and scroll position' ([regex]::Match($again,'tab=(\d+)').Value -eq [regex]::Match($page,'tab=(\d+)').Value -and [regex]::Match($again,'offset=(\d+)').Value -eq [regex]::Match($bottom,'offset=(\d+)').Value -and [PrivacyPageProbe]::IsWindowVisible([PrivacyPageProbe]::Control($main,501))) $again
 Cmd close-settings;$settings=Page-State
 Check 'closing privacy preserves the Settings tab' ($settings.Contains('page=settings') -and $settings.Contains('visible=true')) $settings
 Cmd close-settings;Check 'closing Settings releases both native page trees' ((Page-State).StartsWith('open=false')) (Page-State)
 Stop-Browser
 Launch $true;Cmd privacy-page;$page=Page-State
 Check 'private window exposes privacy page with normal profile controls disabled' ($page.Contains('page=privacy') -and !(501,511,512,514,528|Where-Object {[PrivacyPageProbe]::IsWindowEnabled([PrivacyPageProbe]::Control($main,$_))})) $page
 # Direct notifications cannot bypass the disabled controls or private host guards.
 Select-Choice 514 4;Select-Choice 501 0;$h=[PrivacyPageProbe]::Control($main,511);[void][PrivacyPageProbe]::SendMessageW($h,0xF1,[IntPtr]1,[IntPtr]::Zero);[void][PrivacyPageProbe]::SendMessageW([PrivacyPageProbe]::GetParent($h),0x111,[IntPtr]511,$h)
 Click 503;Cmd state;$prefState=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'private host guards reject cleanup changes and keep privacy preferences memory-only' (!(Test-Path (Join-Path $data native-preferences.v1)) -and $prefState.Contains('private=true') -and $prefState.Contains('httpsFirst=false')) $prefState
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned normal/private windows, real native controls and immediate saves, separate Settings/privacy tab lifecycle, bounded scrolling and private host guards. PrintWindow captures for visual QA. No global keystrokes, personal profiles or signing.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
