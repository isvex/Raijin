[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Middle-click (and Ctrl+click) on a link opens it in a new background tab (owner request 2026-11-17), while the popup policy still refuses
# scripts. OWNED disposable profile, loopback pages, no DevTools. Real mouse/keyboard input is sent only after the owned test window is verified
# foreground and under the cursor (cursor put back; Ctrl released). The saved session (written within 10 s) shows which pages exist.
# Checks: middle-click on a link opens it in a new tab and keeps the current page in front; Ctrl+click does the same; middle-click on plain
# text opens nothing; a page's own window.open on a user click is still refused (no tab), even with a guessed window name.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class McWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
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
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowText(h,s,512);return s.ToString();}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/middle-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
# Page layout (100 px rows): a link, a second link, plain text, and a button whose click handler calls window.open (with a guessed name).
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 $html=if($path -eq '/'){"<!doctype html><title>links home</title><style>body{margin:0;font:32px sans-serif}div,a{display:block;height:100px;line-height:100px;padding-left:20px}</style><a id=one href='/one'>first link</a><a id=two href='/two'>second link</a><div>plain text</div><div id=btn onclick=""window.open('/popup','raijin-tab-0000000000000000')"">script button</div><div onauxclick=""window.open('/popup2')"">script middle area</div>"}else{"<!doctype html><title>page$path</title><p>page$path</p>"}
 $b=[Text.Encoding]::UTF8.GetBytes($html);$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
function Tabs{Cmd 'state';Start-Sleep -Milliseconds 250;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*'})}
function Session{Start-Sleep 12;$f=Join-Path $data 'native-session.v1';if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
# Clicks the row at page y (CSS px) with the given button; ctrl holds Ctrl for a left click.
function ClickRow([int]$cssY,[string]$button,[switch]$Ctrl){$h=$p.MainWindowHandle;[McWin]::Front($h);Start-Sleep -Milliseconds 400;$r=New-Object McWin+RECT;[void][McWin]::GetWindowRect([McWin]::Render($h),[ref]$r)
 $scale=[McWin]::GetDpiForWindow($h)/96.0;$x=$r.L+[int](60*$scale);$y=$r.T+[int]($cssY*$scale)
 if(![McWin]::Owned($h,$x,$y)){return 'not clicked: owned window not foreground under the target'}
 [void][McWin]::SetCursorPos($x,$y);Start-Sleep -Milliseconds 150;if(![McWin]::Owned($h,$x,$y)){return 'not clicked: foreground changed'}
 if($Ctrl){[McWin]::keybd_event(0x11,0,0,[UIntPtr]::Zero)}
 try{if($button -eq 'middle'){[McWin]::mouse_event(0x20,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 40;[McWin]::mouse_event(0x40,0,0,0,[UIntPtr]::Zero)}else{[McWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 40;[McWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}}
 finally{if($Ctrl){[McWin]::keybd_event(0x11,0,2,[UIntPtr]::Zero)};[void][McWin]::SetCursorPos($cursor.X,$cursor.Y)};Start-Sleep 2;'clicked'}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
Add-Type -AssemblyName System.Windows.Forms
$server=$null;$p=$null;$cursor=New-Object McWin+POINT;[void][McWin]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 Cmd "navigate-active:$base/";$w=[Diagnostics.Stopwatch]::StartNew();while([McWin]::Title($p.MainWindowHandle) -notlike '*links home*' -and $w.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 200};Start-Sleep 1
 $n0=@(Tabs).Count
 $c=ClickRow 50 'middle';$t=Tabs;$s=Session;$active=@($t|?{$_ -like '*active=true*'})
 Check 'middle-click on a link opens it in a new tab' ($t.Count -eq $n0+1 -and $s -like "*$base/one*") "$c; tabs $n0 -> $($t.Count)"
 Check 'the current page stays in front (the new tab opens in the background)' ($active.Count -eq 1 -and $active[0] -like 'tab=0;*' -and [McWin]::Title($p.MainWindowHandle) -like '*links home*') ([McWin]::Title($p.MainWindowHandle))
 $n1=$t.Count;$c=ClickRow 150 'left' -Ctrl;$t=Tabs;$s=Session
 Check 'Ctrl+click on a link opens it in a new background tab' ($t.Count -eq $n1+1 -and $s -like "*$base/two*" -and [McWin]::Title($p.MainWindowHandle) -like '*links home*') "$c; tabs $n1 -> $($t.Count)"
 $n2=$t.Count;$c=ClickRow 250 'middle';$t=Tabs
 Check 'middle-click on plain text opens nothing' ($t.Count -eq $n2) "$c; tabs $n2 -> $($t.Count)"
 $c=ClickRow 350 'left';$c2=ClickRow 450 'middle';$t=Tabs;$s=Session
 Check "a page's own window.open on a click is still refused, even with a guessed name or on a middle click" ($t.Count -eq $n2 -and $s -notlike '*/popup*') "$c/$c2; tabs $n2 -> $($t.Count)"
}finally{[void][McWin]::SetCursorPos($cursor.X,$cursor.Y);if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 5){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
