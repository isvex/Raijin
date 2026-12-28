[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate)
# Owned fixture commands invoke the production F11/Escape paths; system commands target only the verified owned HWND.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Fresh evidence output required.'}
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class FullscreenProbe{
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool GetClientRect(IntPtr h,out R r);
 [DllImport("user32.dll")]static extern bool ClientToScreen(IntPtr h,ref P p);
 [DllImport("user32.dll")]public static extern bool IsZoomed(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern int GetWindowLongW(IntPtr h,int i);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]static extern IntPtr MonitorFromWindow(IntPtr h,uint flags);
 [DllImport("user32.dll")]static extern bool GetMonitorInfoW(IntPtr h,ref M m);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;public override string ToString(){return L+","+T+","+Rt+","+B;}}
 [StructLayout(LayoutKind.Sequential)]struct P{public int X,Y;}
 [StructLayout(LayoutKind.Sequential)]struct M{public uint size;public R bounds,work;public uint flags;}
 static M MonitorInfo(IntPtr h){var m=new M{size=(uint)Marshal.SizeOf(typeof(M))};if(!GetMonitorInfoW(MonitorFromWindow(h,2),ref m))throw new Exception("monitor");return m;}
 public static R Monitor(IntPtr h){return MonitorInfo(h).bounds;}
 public static R WorkArea(IntPtr h){return MonitorInfo(h).work;}
 public static R ClientBounds(IntPtr h){R r;var p=new P();if(!GetClientRect(h,out r)||!ClientToScreen(h,ref p))throw new Exception("client bounds");return new R{L=p.X+r.L,T=p.Y+r.T,Rt=p.X+r.Rt,B=p.Y+r.B};}
 public static IntPtr Owned(int pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var s=new StringBuilder(128);GetClassNameW(h,s,128);if(p==pid&&s.ToString()=="RaijinNativeShell")found=h;return true;},IntPtr.Zero);return found;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$p=$null;$failure=$null;$motionSamples=@()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/fullscreen-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$file=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($file,$text);for($i=0;$i -lt 100 -and (Test-Path $file);$i++){Start-Sleep -Milliseconds 50};if(Test-Path $file){throw "Command timeout $text"};Start-Sleep -Milliseconds 300}
function Bounds{$r=[FullscreenProbe+R]::new();[void][FullscreenProbe]::GetWindowRect($main,[ref]$r);$r}
function Tab-Identity{$line=Get-Content (Join-Path $data native-state.txt) -First 1; (($line -split ';') -match '^(id|epoch|navigation|document)=') -join ';'}
function State{Cmd state;Get-Content (Join-Path $data native-fullscreen-state.txt) -Raw}
function System-Command($code){[void][FullscreenProbe]::PostMessageW($main,0x112,[IntPtr]$code,[IntPtr]0);Start-Sleep -Milliseconds 650}
function Check-MaximizedClient($name){
 $client=[FullscreenProbe]::ClientBounds($main)
 $work=[FullscreenProbe]::WorkArea($main)
 Check $name ($client.Rt -gt $client.L -and $client.B -gt $client.T -and $client.L -ge ($work.L-1) -and $client.T -ge ($work.T-1) -and $client.Rt -le ($work.Rt+1) -and $client.B -le ($work.B+1)) "client=$client work=$work"
}
try{
 $args=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($InPrivate){$args+='--inprivate'}
 $p=Start-Process $NativeExe -ArgumentList $args -PassThru
 $main=[IntPtr]::Zero;for($i=0;$i -lt 100 -and $main -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 100;$main=[FullscreenProbe]::Owned($p.Id)}
 if($main -eq [IntPtr]::Zero){throw 'Owned window unavailable.'}
 $ready=$false;for($i=0;$i -lt 80 -and !$ready;$i++){Cmd state;$ready=(Get-Content (Join-Path $data native-state.txt) -Raw) -match 'loading=false;epoch=[0-9]+;navigation=[1-9][0-9]*;document=[1-9][0-9]*;'}
 if(!$ready){throw 'Initial owned document never committed.'}
 $before=Bounds;$style=[FullscreenProbe]::GetWindowLongW($main,-16)
 Check 'normal custom frame keeps caption style for native shell transitions' (($style -band 0xC00000) -eq 0xC00000) $style
 $tab=Tab-Identity
 # Sample actual owned-window geometry while the production shortcut changes the frame; no screenshots or global input.
 $command=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($command,'fullscreen')
 $clock=[Diagnostics.Stopwatch]::StartNew();$samples=[Collections.Generic.List[object]]::new()
 while($clock.Elapsed.TotalMilliseconds -lt 700){$samples.Add(@{ms=$clock.ElapsedMilliseconds;bounds=(Bounds).ToString()});Start-Sleep -Milliseconds 5}
 $motionSamples=$samples.ToArray();$distinct=@($motionSamples | ForEach-Object {$_.bounds} | Select-Object -Unique)
 Check 'fullscreen uses a single geometry change' ($distinct.Count -eq 2) "distinctBounds=$($distinct.Count)"
 $state=State;$monitor=[FullscreenProbe]::Monitor($main)
 Check 'F11 fills the actual monitor' ($state.Contains('fullscreen=true;') -and (Bounds).ToString() -eq $monitor.ToString()) "$(Bounds); $state"
 Check 'fullscreen hides the real address control and chrome accessibility actions' (![FullscreenProbe]::IsWindowVisible([FullscreenProbe]::GetDlgItem($main,1)) -and $state.Contains('chromeActions=0')) 'no hidden frame actions'
 $prefs=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'fullscreen content starts at the monitor origin' ($prefs -match 'contentLeft=0;contentTop=0;') $prefs
 Cmd exit-fullscreen;$state=State
 Check 'Escape restores the exact normal bounds and leaves fullscreen' ($state.Contains('fullscreen=false;') -and (Bounds).ToString() -eq $before.ToString()) "$(Bounds); $state"
 Check 'normal frame restores its address control and original styles' ([FullscreenProbe]::IsWindowVisible([FullscreenProbe]::GetDlgItem($main,1)) -and [FullscreenProbe]::GetWindowLongW($main,-16) -eq $style) 'actual HWND flags'
 System-Command 0xF030;Check 'native maximize system command still works' ([FullscreenProbe]::IsZoomed($main)) (Bounds)
 Check-MaximizedClient 'the maximized client fits inside the monitor work area'
 $maximized=Bounds;Cmd fullscreen;Check 'fullscreen also fills the monitor from maximized mode' ((Bounds).ToString() -eq ([FullscreenProbe]::Monitor($main)).ToString()) (Bounds)
 Cmd exit-fullscreen;Check 'leaving fullscreen restores maximized mode and its work-area bounds' ([FullscreenProbe]::IsZoomed($main) -and (Bounds).ToString() -eq $maximized.ToString()) (Bounds)
 Check-MaximizedClient 'the restored maximized client still fits inside the work area'
 System-Command 0xF120;Check 'native restore returns to the original normal window' (![FullscreenProbe]::IsZoomed($main) -and (Bounds).ToString() -eq $before.ToString()) (Bounds)
 System-Command 0xF020;Check 'native minimize system command minimizes the owned window' ([FullscreenProbe]::IsIconic($main)) 'IsIconic'
 System-Command 0xF120;Check 'restore after minimize preserves the original window bounds' (![FullscreenProbe]::IsIconic($main) -and (Bounds).ToString() -eq $before.ToString()) (Bounds)
 Cmd state;$after=Tab-Identity
 Check 'all window transitions preserve the existing tab and document identity' ($after -eq $tab) $after
 Check 'fullscreen viewing creates no saved theme/layout preferences' (!(Test-Path (Join-Path $data native-preferences.v1))) 'view-only state'
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p){Stop-NativeFixture $p $data}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();motionSamples=$motionSamples;scope='Owned actual HWND geometry/styles, production F11/Escape through opt-in fixture, native WM_SYSCOMMAND, tab identity and preference isolation. Actual window geometry sampled; composited animation and physical input require separate observation.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
