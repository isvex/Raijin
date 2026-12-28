[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Rearranging the bookmarks (favorites) bar by dragging, as tabs are (owner request 2026-11-17). OWNED disposable profile seeded with three
# favorites on loopback pages; real mouse input only after the owned window is verified foreground and under the cursor (cursor put back).
# Checks: dragging the first button past the others moves it to the end and the order is saved; the drag does not open the bookmark;
# a press without movement still opens it; the saved order survives a restart.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class BrWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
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
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName2(IntPtr h,StringBuilder s,int n);
 public static string Under(int x,int y){var h=WindowFromPoint(new POINT{X=x,Y=y});var s=new StringBuilder(64);GetClassName(h,s,64);return s.ToString()+" "+h;}
 public static bool Owned(IntPtr main,int x,int y){return GetForegroundWindow()==main&&GetAncestor(WindowFromPoint(new POINT{X=x,Y=y}),2)==main;}
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowText(h,s,512);return s.ToString();}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/bmorder-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>page$path</title><p>page$path</p>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
[IO.File]::WriteAllText((Join-Path $data 'native-bookmarks.v1'),"RaijinNativeBookmarks=1`n$base/a`t1`t`tAAAA`n$base/b`t2`t`tBBBB`n$base/c`t3`t`tCCCC`n")
function Order{(Get-Content (Join-Path $data 'native-bookmarks.v1')|Select -Skip 1|%{($_ -split "`t")[3]}) -join ','}
function Launch{$q=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$q.Refresh();if($q.MainWindowHandle -ne 0){break}};Start-Sleep 3;$q}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
# The bar sits right above the page and starts at the page's left edge; buttons start 2 px in, the first one's icon 10-28 px in.
function Bar{$h=$p.MainWindowHandle;$r=New-Object BrWin+RECT;[void][BrWin]::GetWindowRect([BrWin]::Render($h),[ref]$r);$s=[BrWin]::GetDpiForWindow($h)/96.0;@{x=$r.L+[int](20*$s);y=$r.T-[int](17*$s);s=$s}}
function Rect2{$r=New-Object BrWin+RECT;[void][BrWin]::GetWindowRect([BrWin]::Render($p.MainWindowHandle),[ref]$r);"$($r.L),$($r.T),$($r.R),$($r.B)"}
function Mouse([int]$x,[int]$y){if(![BrWin]::Owned($p.MainWindowHandle,$x,$y)){throw 'The owned window is not foreground under the bar; no input sent.'};[void][BrWin]::SetCursorPos($x,$y)}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null;$cursor=New-Object BrWin+POINT;[void][BrWin]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Launch;Cmd "navigate-active:$base/home";$w=[Diagnostics.Stopwatch]::StartNew();while(([BrWin]::Title($p.MainWindowHandle) -notlike '*page/home*' -or [BrWin]::Render($p.MainWindowHandle) -eq [IntPtr]::Zero) -and $w.ElapsedMilliseconds -lt 20000){Start-Sleep -Milliseconds 200};Start-Sleep 1;if([BrWin]::Render($p.MainWindowHandle) -eq [IntPtr]::Zero){throw 'The page did not appear; no input sent.'};[BrWin]::Front($p.MainWindowHandle);Start-Sleep -Milliseconds 400
 $b=Bar;$before=Order;$title0=[BrWin]::Title($p.MainWindowHandle)
 Mouse $b.x $b.y;Start-Sleep -Milliseconds 100;[BrWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 100
 try{for($dx=0;$dx -le [int](420*$b.s);$dx+=[int](12*$b.s)){Mouse ($b.x+$dx) $b.y;Start-Sleep -Milliseconds 25}}finally{[BrWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}
 Start-Sleep 1;$after=Order;$title1=[BrWin]::Title($p.MainWindowHandle)
 Check 'dragging the first favorite past the others moves it to the end and saves the order' ($before -eq 'AAAA,BBBB,CCCC' -and $after -eq 'BBBB,CCCC,AAAA') "$before -> $after"
 Check 'the drag does not open the favorite' ($title1 -eq $title0) "title '$title1'"
 $b=Bar;Mouse $b.x $b.y;Start-Sleep -Milliseconds 100;[BrWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 60;[BrWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
 $w=[Diagnostics.Stopwatch]::StartNew();while([BrWin]::Title($p.MainWindowHandle) -notlike '*page/b*' -and $w.ElapsedMilliseconds -lt 8000){Start-Sleep -Milliseconds 200}
 Check 'a click without moving still opens the favorite (now BBBB, first)' ([BrWin]::Title($p.MainWindowHandle) -like '*page/b*') ([BrWin]::Title($p.MainWindowHandle))
 [void][BrWin]::SetCursorPos($cursor.X,$cursor.Y)
 try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}
 $p=Launch;Check 'the new order survives a restart' ((Order) -eq 'BBBB,CCCC,AAAA') (Order)
 # A new folder is empty, and an empty folder must move like anything else (reported 2026-12-14). Drag it before the favorite.
 try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}
 [IO.File]::WriteAllText((Join-Path $data 'native-bookmarks.v1'),"RaijinNativeBookmarks=1`n$base/a`t1`t`tAAAA`nfolder`tNEW`n")
 function Place{$l=@(Get-Content (Join-Path $data 'native-bookmarks.v1')|?{$_ -like "bar`t*"});if($l.Count){($l[0] -split "`t")[1]}else{'none'}}
 $p=Launch;Cmd "navigate-active:$base/home";$w=[Diagnostics.Stopwatch]::StartNew();while(([BrWin]::Title($p.MainWindowHandle) -notlike '*page/home*' -or [BrWin]::Render($p.MainWindowHandle) -eq [IntPtr]::Zero) -and $w.ElapsedMilliseconds -lt 20000){Start-Sleep -Milliseconds 200};Start-Sleep 1;[BrWin]::Front($p.MainWindowHandle);Start-Sleep -Milliseconds 500
 $b=Bar;$before=Place;$from=$b.x+[int](100*$b.s)
 Mouse $from $b.y;Start-Sleep -Milliseconds 100;[BrWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 100
 try{for($dx=0;$dx -le [int](100*$b.s);$dx+=[int](10*$b.s)){Mouse ($from-$dx) $b.y;Start-Sleep -Milliseconds 25}}finally{[BrWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}
 Start-Sleep 1;Check 'an empty folder can be dragged before a favorite and stays there' ($before -eq 'none' -and (Place) -eq '0') "place $before -> $(Place)"
}finally{[void][BrWin]::SetCursorPos($cursor.X,$cursor.Y);if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 5){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
