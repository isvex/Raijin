[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A page's own full screen (a video player's full-screen button), owner report 2026-11-17, on an OWNED disposable profile with a loopback page.
# No DevTools is attached (a debugger can change what a page may do): the player is clicked with a real mouse click, sent only after the owned
# test window is verified foreground and under the cursor (cursor put back); the page reports the outcome in its title, which Raijin shows in
# the window title. Checks: the whole window goes full screen (no frame, toolbar or tabs; the page covers the monitor); the page leaving full
# screen by itself restores the window exactly; Esc ends the window's and the page's full screen; with F11 already on, the page leaving keeps F11.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class PfWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowText(h,s,512);return s.ToString();}
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,EnumProc f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 public static IntPtr Render(IntPtr main){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{var s=new StringBuilder(64);GetClassName(h,s,64);if(s.ToString()=="Chrome_RenderWidgetHostHWND"&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found;}
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool BringWindowToTop(IntPtr h);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,IntPtr p);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool f);
 public static void Front(IntPtr h){uint fg=GetWindowThreadProcessId(GetForegroundWindow(),IntPtr.Zero);uint me=GetCurrentThreadId();bool a=fg!=me&&AttachThreadInput(me,fg,true);BringWindowToTop(h);SetForegroundWindow(h);if(a)AttachThreadInput(me,fg,false);}
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint f);
 public static bool Owned(IntPtr main,int x,int y){return GetForegroundWindow()==main&&GetAncestor(WindowFromPoint(new POINT{X=x,Y=y}),2)==main;}
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/pagefs-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
# /player: a click asks for full screen; /auto: the page also leaves full screen by itself 2.5 s later. The title reports the state.
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$auto=$line -like '*/auto*'
 $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>FS idle</title><body style='margin:0;background:#222'><div id=player style='width:100vw;height:100vh;background:#0a6'></div><script>document.addEventListener('fullscreenchange',()=>{document.title=document.fullscreenElement?'FS on':'FS off';$(if($auto){"if(document.fullscreenElement)setTimeout(()=>document.exitFullscreen(),2500);"})});player.onclick=()=>player.requestFullscreen().catch(e=>document.title='FS denied '+e.message)</script>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
function Fs{Cmd 'state';Start-Sleep -Milliseconds 250;(Get-Content (Join-Path $data native-fullscreen-state.txt) -Raw).Trim()}
function Rect($h){$r=New-Object PfWin+RECT;[void][PfWin]::GetWindowRect($h,[ref]$r);"$($r.L),$($r.T),$($r.R),$($r.B)"}
function Monitor{$s=[Windows.Forms.Screen]::FromHandle($p.MainWindowHandle).Bounds;"$($s.Left),$($s.Top),$($s.Right),$($s.Bottom)"}
function Covered{$m=Monitor;(Rect $p.MainWindowHandle) -eq $m -and (Rect ([PfWin]::Render($p.MainWindowHandle))) -eq $m}
function Title{[PfWin]::Title($p.MainWindowHandle)}
function Until([scriptblock]$c,[int]$ms=6000){$w=[Diagnostics.Stopwatch]::StartNew();while($w.ElapsedMilliseconds -lt $ms){if(& $c){return $true};Start-Sleep -Milliseconds 150};$false}
function ClickPlayer{$h=$p.MainWindowHandle;[PfWin]::Front($h);Start-Sleep -Milliseconds 400;$r=New-Object PfWin+RECT;[void][PfWin]::GetWindowRect([PfWin]::Render($h),[ref]$r);$x=[int](($r.L+$r.R)/2);$y=[int](($r.T+$r.B)/2)
 if(![PfWin]::Owned($h,$x,$y)){return 'not clicked: the owned window is not foreground under the player'}
 [void][PfWin]::SetCursorPos($x,$y);Start-Sleep -Milliseconds 150;if(![PfWin]::Owned($h,$x,$y)){return 'not clicked: foreground changed'}
 [PfWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 40;[PfWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero);[void][PfWin]::SetCursorPos($cursor.X,$cursor.Y);'clicked'}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null;$cursor=New-Object PfWin+POINT;[void][PfWin]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 Cmd "navigate-active:$base/auto";[void](Until {(Title) -like '*FS idle*'} 15000);Start-Sleep 1;$normal=Rect $p.MainWindowHandle
 $c=ClickPlayer;$on=Until {(Title) -like '*FS on*' -and (Fs) -like 'fullscreen=true;page=true*' -and (Covered)}
 Check "the player's full-screen button makes the whole window full screen (page covers the monitor)" $on "$c; title '$(Title)'; $(Fs); window $(Rect $p.MainWindowHandle) page $(Rect ([PfWin]::Render($p.MainWindowHandle))) monitor $(Monitor)"
 $off=Until {(Title) -like '*FS off*' -and (Fs) -like 'fullscreen=false;page=false*' -and (Rect $p.MainWindowHandle) -eq $normal} 8000
 Check 'the page leaving full screen by itself restores the window exactly' $off "title '$(Title)'; $(Fs); window $(Rect $p.MainWindowHandle), before $normal"
 Cmd "navigate-active:$base/player";[void](Until {(Title) -like '*FS idle*'} 15000);Start-Sleep 1
 $c=ClickPlayer;[void](Until {(Fs) -like 'fullscreen=true;page=true*'})
 Cmd 'exit-fullscreen';$ok=Until {(Fs) -like 'fullscreen=false;page=false*' -and (Rect $p.MainWindowHandle) -eq $normal -and (Title) -like '*FS off*'}
 Check 'Esc ends full screen for the window and the page (the player returns to its place)' $ok "$c; title '$(Title)'; $(Fs)"
 Cmd 'fullscreen';[void](Until {(Fs) -like 'fullscreen=true;page=false*'})
 Cmd "navigate-active:$base/auto";[void](Until {(Title) -like '*FS idle*'} 15000);Start-Sleep 1
 $c=ClickPlayer;$in=Until {(Fs) -like 'fullscreen=true;page=true*'};$kept=Until {(Title) -like '*FS off*' -and (Fs) -like 'fullscreen=true;page=false*'} 8000
 Check 'with F11 already on, the page leaving its full screen keeps F11' ($in -and $kept) "$c; title '$(Title)'; $(Fs)"
 Cmd 'fullscreen';$ok=Until {(Fs) -like 'fullscreen=false;*' -and (Rect $p.MainWindowHandle) -eq $normal}
 Check 'F11 again restores the window' $ok "$(Fs); window $(Rect $p.MainWindowHandle)"
}finally{[void][PfWin]::SetCursorPos($cursor.X,$cursor.Y);if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 5){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
