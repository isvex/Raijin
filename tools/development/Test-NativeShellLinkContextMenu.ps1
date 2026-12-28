[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A real right-click on a text link (0.9.5.9 crashed here: the link menu read ContextMenuTarget properties one vtable slot off).
# Synthetic DevTools input does not raise WebView2's ContextMenuRequested, so this sends real mouse input: only after the owned
# test window is verified foreground and under the cursor (the cursor is put back afterwards). Owned profile, loopback page only.
# Checks: Raijin survives the right-click, the menu's first item is Raijin's "Open link in new tab" and opens the link in a new tab.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class LinkMenuInput{
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int c);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,IntPtr p);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool f);
 [DllImport("user32.dll")]static extern bool BringWindowToTop(IntPtr h);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint f);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,EnumProc f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 public static bool Front(IntPtr h){uint fg=GetWindowThreadProcessId(GetForegroundWindow(),IntPtr.Zero);uint me=GetCurrentThreadId();bool a=fg!=me&&AttachThreadInput(me,fg,true);BringWindowToTop(h);bool ok=SetForegroundWindow(h);if(a)AttachThreadInput(me,fg,false);return ok;}
 public static IntPtr Render(IntPtr main){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{var s=new StringBuilder(64);GetClassName(h,s,64);if(s.ToString()=="Chrome_RenderWidgetHostHWND"&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static bool Owned(IntPtr main,int x,int y){var p=new POINT{X=x,Y=y};return GetForegroundWindow()==main&&GetAncestor(WindowFromPoint(p),2)==main;}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$dbg=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/linkmenu-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 $html=if($path -eq '/'){"<!doctype html><title>links</title><p style='font:28px sans-serif;margin:120px'><a id=t href='/target'>A plain text link to right-click</a></p>"}else{"<!doctype html><title>target$path</title><p id=ok>OK$path</p>"}
 $b=[Text.Encoding]::UTF8.GetBytes($html);$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Pages{try{@((Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 5)|%{$_}|?{$_.type -eq 'page'})}catch{@()}}
function Eval($t,[string]$e){$w=[Net.WebSockets.ClientWebSocket]::new();[void]$w.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $m=@{id=1;method='Runtime.evaluate';params=@{expression=$e;returnByValue=$true}}|ConvertTo-Json -Compress;$b=[Text.Encoding]::UTF8.GetBytes($m);[void]$w.SendAsync([ArraySegment[byte]]::new($b),'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $buf=New-Object byte[] 65536;while($true){$ms=New-Object IO.MemoryStream;do{$r=$w.ReceiveAsync([ArraySegment[byte]]::new($buf),[Threading.CancellationToken]::None).GetAwaiter().GetResult();$ms.Write($buf,0,$r.Count)}until($r.EndOfMessage);$j=[Text.Encoding]::UTF8.GetString($ms.ToArray())|ConvertFrom-Json;if($j.id -eq 1){$w.Dispose();return $j.result.result.value}}}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null;$cursor=New-Object LinkMenuInput+POINT;[void][LinkMenuInput]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg";$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3;$main=$p.MainWindowHandle
 [IO.File]::WriteAllText((Join-Path $data "native-commands-$($p.Id).txt"),"navigate-active:$base/");Start-Sleep 4
 $t=$null;for($i=0;$i -lt 20 -and !$t;$i++){$t=Pages|?{$_.url -eq "$base/"}|Select -First 1;if(!$t){Start-Sleep 1}}
 $v=Eval $t "(()=>{const b=document.getElementById('t').getBoundingClientRect();return JSON.stringify({x:b.x+40,y:b.y+b.height/2,dpr:devicePixelRatio})})()";$c=$v|ConvertFrom-Json
 [void][LinkMenuInput]::ShowWindow($main,9);[void][LinkMenuInput]::Front($main);Start-Sleep -Milliseconds 600
 $rr=New-Object LinkMenuInput+RECT;[void][LinkMenuInput]::GetWindowRect([LinkMenuInput]::Render($main),[ref]$rr);$sx=[int]($rr.L+$c.x*$c.dpr);$sy=[int]($rr.T+$c.y*$c.dpr)
 if(![LinkMenuInput]::Owned($main,$sx,$sy)){throw 'The owned test window is not foreground under the link; no input sent.'}
 [void][LinkMenuInput]::SetCursorPos($sx,$sy);Start-Sleep -Milliseconds 200
 if(![LinkMenuInput]::Owned($main,$sx,$sy)){throw 'Foreground changed before the click; no input sent.'}
 [LinkMenuInput]::mouse_event(8,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 60;[LinkMenuInput]::mouse_event(16,0,0,0,[UIntPtr]::Zero);Start-Sleep 2
 $p.Refresh();$wer=@(Get-CimInstance Win32_Process -Filter "Name='WerFault.exe'"|?{$_.CommandLine -match "-p $($p.Id)\b"}).Count
 Check 'Raijin survives a real right-click on a text link' (!$p.HasExited -and $wer -eq 0) "exited=$($p.HasExited) errorReports=$wer"
 if(!$p.HasExited -and $wer -eq 0 -and [LinkMenuInput]::GetForegroundWindow() -eq $main){
  [LinkMenuInput]::keybd_event(0x28,0,0,[UIntPtr]::Zero);[LinkMenuInput]::keybd_event(0x28,0,2,[UIntPtr]::Zero);Start-Sleep -Milliseconds 200
  if([LinkMenuInput]::GetForegroundWindow() -eq $main){[LinkMenuInput]::keybd_event(0x0D,0,0,[UIntPtr]::Zero);[LinkMenuInput]::keybd_event(0x0D,0,2,[UIntPtr]::Zero)}
  $ok=$false;for($i=0;$i -lt 20 -and !$ok;$i++){Start-Sleep -Milliseconds 300;$ok=@(Pages|?{$_.url -eq "$base/target"}).Count -ge 1}
  $urls=@(Pages|%{$_.url})
  Check "the menu's first item opens the link in a new tab, the page stays" ($ok -and $urls -contains "$base/") ($urls -join ' ')
 }else{Check "the menu's first item opens the link in a new tab, the page stays" $false 'menu not reachable'}
}finally{[void][LinkMenuInput]::SetCursorPos($cursor.X,$cursor.Y)
 if($p){Get-CimInstance Win32_Process -Filter "Name='WerFault.exe'"|?{$_.CommandLine -match "-p $($p.Id)\b"}|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};try{if(!$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}}
 if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 2){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
