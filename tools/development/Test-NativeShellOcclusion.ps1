[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Covered-window handling (occlusion.rs): a page fully covered by an ordinary opaque window stops rendering and resumes promptly when
# uncovered; anything uncertain keeps it rendering. Owned Raijin profile, owned WinForms cover windows, loopback pages; no keystrokes.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
if(-not ('OccWin' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;public static class OccWin{[DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int hh,bool r);[DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int c);[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int hh,uint f);public struct R{public int L,T,Rt,B;}}'}
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$dbg=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/occlusion-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$page="<!doctype html><title>anim</title><script>window.__n=0;window.__t=[];(function f(){window.__n++;window.__t.push(Date.now());if(window.__t.length>4000)window.__t.splice(0,2000);requestAnimationFrame(f)})()</script><h1>anim</h1>"
$server=Start-Job -ArgumentList $port,$page -ScriptBlock {param($port,$page);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$b=[Text.Encoding]::UTF8.GetBytes($page);$open=[Collections.Generic.List[object]]::new()
 try{while($true){if($l.Pending()){$open.Add([pscustomobject]@{c=$l.AcceptTcpClient();t=[DateTime]::UtcNow})};[void]$open.RemoveAll({param($o)if(!$o.c.Connected -or ([DateTime]::UtcNow-$o.t).TotalSeconds -gt 30){$o.c.Close();$true}else{$false}});$o=$open.Find({param($o)$o.c.GetStream().DataAvailable});if(!$o){Start-Sleep -Milliseconds 2;continue};[void]$open.Remove($o);$c=$o.c
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);[void]$r.ReadLine();while($r.ReadLine()){};$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
$script:id=0
function Eval($like,[string]$e){$t=(Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 3)|%{$_}|?{$_.type -eq 'page' -and $_.url -like $like}|Select -First 1;$ws=[Net.WebSockets.ClientWebSocket]::new();[void]$ws.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id++
 $m=@{id=$script:id;method='Runtime.evaluate';params=@{expression=$e;returnByValue=$true}}|ConvertTo-Json -Compress;$b=[Text.Encoding]::UTF8.GetBytes($m);[void]$ws.SendAsync([ArraySegment[byte]]::new($b),'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $buf=New-Object byte[] 262144;while($true){$ms=New-Object IO.MemoryStream;do{$r=$ws.ReceiveAsync([ArraySegment[byte]]::new($buf),[Threading.CancellationToken]::None).GetAwaiter().GetResult();$ms.Write($buf,0,$r.Count)}until($r.EndOfMessage);$j=[Text.Encoding]::UTF8.GetString($ms.ToArray())|ConvertFrom-Json;if($j.id -eq $script:id){$ws.Dispose();return $j.result.result.value}}}
function Fps($like,[double]$sec=1.5){$a=Eval $like 'window.__n';Start-Sleep -Milliseconds ([int]($sec*1000));$b=Eval $like 'window.__n';[Math]::Round(($b-$a)/$sec)}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
function Cover($x,$y,$w,$h,[double]$opacity=1){$f=New-Object Windows.Forms.Form;$f.FormBorderStyle='None';$f.BackColor=[Drawing.Color]::Black;$f.TopMost=$true;$f.ShowInTaskbar=$false;$f.StartPosition='Manual';$f.Bounds=New-Object Drawing.Rectangle($x,$y,$w,$h);if($opacity -lt 1){$f.Opacity=$opacity};$f.Show();[Windows.Forms.Application]::DoEvents();$f}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$p=$null
try{
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg";$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null
 for($i=0;$i -lt 120;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};$h=$p.MainWindowHandle;[void][OccWin]::MoveWindow($h,100,100,1300,850,$true);Start-Sleep 2
 Cmd "navigate-active:$base/a";Start-Sleep 3;Add-Content (Join-Path $data open.txt) "$base/b";Start-Sleep 4;Cmd 'select:0';Start-Sleep 2
 $r=New-Object OccWin+R;[void][OccWin]::GetWindowRect($h,[ref]$r)
 $f0=Fps '*/a';Check 'the visible page renders' ($f0 -gt 30) "$f0 fps"
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T+40);Start-Sleep 1;$f1=Fps '*/a';Check 'a fully covered page stops rendering' ($f1 -le 2) "$f1 fps"
 $closeAt=[DateTimeOffset]::Now.ToUnixTimeMilliseconds();$c.Close();$c.Dispose();[Windows.Forms.Application]::DoEvents();Start-Sleep 1
 $first=Eval '*/a' "window.__t.find(t=>t>$closeAt)";$lat=if($first){$first-$closeAt}else{-1};Check 'uncovering resumes rendering within 300 ms' ($lat -ge 0 -and $lat -le 300) "$lat ms";$f2=Fps '*/a';Check 'and keeps rendering' ($f2 -gt 30) "$f2 fps"
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T-60);Start-Sleep 1;$f3=Fps '*/a';Check 'a cover leaving a strip of the page visible keeps it rendering' ($f3 -gt 30) "$f3 fps";$c.Close();$c.Dispose()
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T+40) 0.97;Start-Sleep 1;$f4=Fps '*/a';Check 'a see-through (layered) cover keeps it rendering' ($f4 -gt 30) "$f4 fps";$c.Close();$c.Dispose()
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T+40);Start-Sleep 1;$shrinkAt=[DateTimeOffset]::Now.ToUnixTimeMilliseconds();[void][OccWin]::SetWindowPos($c.Handle,[IntPtr]::Zero,$r.L,$r.T,200,150,0x14);Start-Sleep 1
 $first=Eval '*/a' "window.__t.find(t=>t>$shrinkAt)";$lat=if($first){$first-$shrinkAt}else{-1};Check 'a covering window shrinking without a move event is noticed within 400 ms' ($lat -ge 0 -and $lat -le 400) "$lat ms";$c.Close();$c.Dispose()
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T+40);Start-Sleep 1;Cmd 'select:1';Start-Sleep 1;$fb=Fps '*/b';Check 'switching tabs while covered keeps the new tab hidden' ($fb -le 2) "$fb fps";$c.Close();$c.Dispose();Start-Sleep 1
 $fb2=Fps '*/b';$fa2=Fps '*/a';Check 'after uncovering, the new tab renders and the old one stays hidden' ($fb2 -gt 30 -and $fa2 -le 2) "b $fb2 fps, a $fa2 fps";Cmd 'select:0';Start-Sleep 1
 $c=Cover ($r.L-20) ($r.T-20) ($r.Rt-$r.L+40) ($r.B-$r.T+40);Start-Sleep 1;[void][OccWin]::ShowWindow($h,6);Start-Sleep 1;$fm=Fps '*/a';Check 'minimizing while covered keeps the page hidden' ($fm -le 2) "$fm fps";[void][OccWin]::ShowWindow($h,9);Start-Sleep 1;$c.Close();$c.Dispose();Start-Sleep 1
 $f5=Fps '*/a';Check 'minimize and restore while covered, then uncover: the page renders' ($f5 -gt 30) "$f5 fps"
 [void][OccWin]::ShowWindow($h,6);Start-Sleep 1;$fm2=Fps '*/a';Check 'a plain minimize hides the page' ($fm2 -le 2) "$fm2 fps";[void][OccWin]::ShowWindow($h,9);Start-Sleep 1;$f6=Fps '*/a';Check 'a plain minimize and restore still renders' ($f6 -gt 30) "$f6 fps"
}finally{if($p){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -ErrorAction SilentlyContinue}};Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$(if(@($checks|?{!$_.success}).Count){'check failed'}else{$null})}|ConvertTo-Json -Depth 4|Set-Content $Output}
