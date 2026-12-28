[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Raijin's right-click items (owner request 2026-11-17) on an OWNED disposable profile with loopback pages; no DevTools. Real input only while
# the owned window (or the right-click menu of its own WebView2 process tree) is in front and the cursor is over the owned page; cursor put
# back. Items are chosen with the arrow keys and Enter, as a person can. Checks (each starts a fresh menu):
#  link: survives the right-click; 1st item opens the link in a new background tab; 2nd adds it to favorites;
#  image: 1st item opens the image in a new background tab;  selected text: 1st item searches it in a new tab (foreground);
#  empty page: 1st item adds the page to favorites.
#  image: "Save image as" shows only the engine's Save As (opened in the fixture's folder) and saves the picture with no second Raijin prompt.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class CmWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(EnumProc f,IntPtr l);
 public static IntPtr Dialog(uint[] pids,string title,bool same){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var s=new StringBuilder(64);GetClassName(h,s,64);if(Array.IndexOf(pids,p)>=0&&s.ToString()=="#32770"&&IsWindowVisible(h)&&(Title(h)==title)==same){found=h;return false;}return true;},IntPtr.Zero);return found;}
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,EnumProc f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 public static IntPtr Render(IntPtr main){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{var s=new StringBuilder(64);GetClassName(h,s,64);if(s.ToString()=="Chrome_RenderWidgetHostHWND"&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found;}
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool BringWindowToTop(IntPtr h);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool f);
 public static void Front(IntPtr h){uint p;uint fg=GetWindowThreadProcessId(GetForegroundWindow(),out p);uint me=GetCurrentThreadId();bool a=fg!=me&&AttachThreadInput(me,fg,true);BringWindowToTop(h);SetForegroundWindow(h);if(a)AttachThreadInput(me,fg,false);}
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint f);
 public static bool Under(IntPtr main,int x,int y){return GetAncestor(WindowFromPoint(new POINT{X=x,Y=y}),2)==main;}
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowText(h,s,512);return s.ToString();}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/ctxmenu-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
# Rows of 100 CSS px: a link, an image (a generated PNG), a word to select, then empty page.
$png=[Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYPj/HwADAgH/eP9pZwAAAABJRU5ErkJggg==')
$serve={param($port,$png);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 if($path -like '/pic.png*'){$b=$png;$type='image/png'}else{$type='text/html';$b=[Text.Encoding]::UTF8.GetBytes($(if($path -eq '/'){"<!doctype html><title>menu home</title><style>body{margin:0;font:40px sans-serif}a,div,img{display:block;height:100px;line-height:100px;padding-left:20px}img{width:200px;padding:0}</style><a href='/target'>the link</a><img src='/pic.png'><div>raijinword</div>"}else{"<!doctype html><title>page$path</title><p>page$path</p>"}))}
 $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
function Tabs{Cmd 'state';Start-Sleep -Milliseconds 250;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*'})}
function Session{Start-Sleep 11;$f=Join-Path $data 'native-session.v1';if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
function Books{$f=Join-Path $data 'native-bookmarks.v1';if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
$owned=New-Object 'Collections.Generic.HashSet[int]'
function OwnedFront{$o=0;[void][CmWin]::GetWindowThreadProcessId([CmWin]::GetForegroundWindow(),[ref]$o);[void]$owned.Clear();foreach($i in (Tree $p.Id)){[void]$owned.Add([int]$i)};$owned.Contains([int]$o)}
function Key([byte]$vk){if(!(OwnedFront)){throw 'Foreground is not Raijin or its own menu; no key sent.'};[CmWin]::keybd_event($vk,0,0,[UIntPtr]::Zero);[CmWin]::keybd_event($vk,0,2,[UIntPtr]::Zero);Start-Sleep -Milliseconds 120}
function Point([int]$cssY){$h=$p.MainWindowHandle;$r=New-Object CmWin+RECT;[void][CmWin]::GetWindowRect([CmWin]::Render($h),[ref]$r);$s=[CmWin]::GetDpiForWindow($h)/96.0;@{x=$r.L+[int](60*$s);y=$r.T+[int]($cssY*$s)}}
function Mouse($pt){if([CmWin]::GetForegroundWindow() -ne $p.MainWindowHandle -or ![CmWin]::Under($p.MainWindowHandle,$pt.x,$pt.y)){throw 'The owned window is not in front under the target; no input sent.'};[void][CmWin]::SetCursorPos($pt.x,$pt.y);Start-Sleep -Milliseconds 120}
# Right-click at a row, then pick the n-th menu item (Down n times, Enter); -Select double-clicks the row first to select its word.
function Menu([int]$cssY,[int]$n,[switch]$Select){[CmWin]::Front($p.MainWindowHandle);Start-Sleep -Milliseconds 400;$pt=Point $cssY;Mouse $pt
 if($Select){[CmWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);[CmWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 80;[CmWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);[CmWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 300;Mouse $pt}
 [CmWin]::mouse_event(8,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 60;[CmWin]::mouse_event(16,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 900;$p.Refresh()
 if($env:CTX_SHOT){Add-Type -AssemblyName System.Drawing;$bmp=New-Object Drawing.Bitmap 900,700;$g=[Drawing.Graphics]::FromImage($bmp);$g.CopyFromScreen($pt.x-100,$pt.y-100,0,0,$bmp.Size);$bmp.Save("$env:CTX_SHOT-$cssY.png");$g.Dispose();$bmp.Dispose()}
 Write-Host "MENUSTATE y=$cssY $(Get-Content (Join-Path $data native-contextmenu-state.txt) -EA SilentlyContinue)"
 if($p.HasExited -or @(Get-CimInstance Win32_Process -Filter "Name='WerFault.exe'"|?{$_.CommandLine -match "-p $($p.Id)\b"}).Count){return 'crashed'}
 for($i=0;$i -lt $n;$i++){Key 0x28};Key 0x0D;Start-Sleep 2;[void][CmWin]::SetCursorPos($cursor.X,$cursor.Y);'chosen'}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null;$cursor=New-Object CmWin+POINT;[void][CmWin]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,$png;Start-Sleep 1
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-download-save-dialog','--test-engine-download-folder') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 Cmd "navigate-active:$base/";$w=[Diagnostics.Stopwatch]::StartNew();while(([CmWin]::Title($p.MainWindowHandle) -notlike '*menu home*' -or [CmWin]::Render($p.MainWindowHandle) -eq [IntPtr]::Zero) -and $w.ElapsedMilliseconds -lt 20000){Start-Sleep -Milliseconds 200};Start-Sleep 1
 $n0=@(Tabs).Count;$r=Menu 50 1;$t=Tabs;$s=Session
 Check 'link: Raijin survives the right-click and "Open link in new tab" opens it in a background tab' ($r -eq 'chosen' -and $t.Count -eq $n0+1 -and $s -like "*$base/target*" -and [CmWin]::Title($p.MainWindowHandle) -like '*menu home*') "$r; tabs $n0 -> $($t.Count)"
 $r=Menu 50 3;$b=Books # third item: "Open link in private window" sits second
 Check 'link: "Add link to bookmarks" saves it' ($r -eq 'chosen' -and $b -like "*$base/target*") "$r"
 $n1=@(Tabs).Count;$r=Menu 150 1;$t=Tabs;$s=Session
 Check 'image: "Open image in new tab" opens the picture in a background tab' ($r -eq 'chosen' -and $t.Count -eq $n1+1 -and $s -like "*$base/pic.png*") "$r; tabs $n1 -> $($t.Count)"
 $r=Menu 400 1;$b=Books
 Check 'empty page: "Add page to bookmarks" saves the page' ($r -eq 'chosen' -and $b -like "*$base/`t*") "$r"
 $n2=@(Tabs).Count;$r=Menu 250 1 -Select;$t=Tabs;$s=Session
 Check 'selected text: "Search ... for" opens a search for it in a new tab' ($r -eq 'chosen' -and $t.Count -eq $n2+1 -and $s -match 'q(uery)?=raijinword') "$r; tabs $n2 -> $($t.Count)"
 Cmd 'select:0';Start-Sleep 1;$saveN=if($env:CTX_SAVE_N){[int]$env:CTX_SAVE_N}else{2};$pic=Join-Path $data 'downloads\pic.png';$r=Menu 150 $saveN;$pids=[uint32[]]@(Tree $p.Id)
 $engine=[IntPtr]::Zero;for($i=0;$i -lt 50 -and $engine -eq [IntPtr]::Zero;$i++){$engine=[CmWin]::Dialog($pids,'Save download',$false);Start-Sleep -Milliseconds 150}
 if($engine -ne [IntPtr]::Zero){[CmWin]::Front($engine);Start-Sleep -Milliseconds 500;Key 0x0D}
 $w=[Diagnostics.Stopwatch]::StartNew();while(!(Test-Path $pic) -and $w.ElapsedMilliseconds -lt 8000){Start-Sleep -Milliseconds 200};Start-Sleep 2
 $second=[CmWin]::Dialog($pids,'Save download',$true);if($second -ne [IntPtr]::Zero){[CmWin]::Front($second);Start-Sleep -Milliseconds 400;Key 0x1B}
 Check 'image: "Save image as" asks once (the engine''s Save As) and saves the picture with no second Raijin prompt' ($r -eq 'chosen' -and $engine -ne [IntPtr]::Zero -and $second -eq [IntPtr]::Zero -and (Test-Path $pic)) "$r; engine=$engine; raijinPrompt=$second; saved=$(Test-Path $pic)"
}finally{[void][CmWin]::SetCursorPos($cursor.X,$cursor.Y);if($p){Get-CimInstance Win32_Process -Filter "Name='WerFault.exe'"|?{$_.CommandLine -match "-p $($p.Id)\b"}|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};if(!$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{}};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 6){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
