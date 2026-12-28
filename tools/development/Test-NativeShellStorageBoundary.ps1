[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native storage boundaries (audit item 8). Owned loopback origins A (127.0.0.1) and B (127.0.0.2) with unique secrets.
# Asserted: a cookie set in a normal window is read back there (control) and after a restart (persistence); it is absent in a
# private window of the same data folder (profile boundary); a cookie set in a private window is gone in the next private
# window (last private close). Recorded, not asserted: what an embedded third-party frame can read (shared, partitioned or
# blocked are all engine policy; the result is stored so a change is visible). Owned windows/data and loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativePrivWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativePrivWin {
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-privacy-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d)
 [IO.File]::WriteAllText((Join-Path $d native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`n");$d}
function Start-Owned($data,[switch]$Private){
 $a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$a+='--private'}
 $p=Start-Process $NativeExe -ArgumentList $a -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Tools($o){Cmd $o 'state';Parse (Get-Content (Join-Path $o.data native-tools-state.txt))[0]}
function Prefs($o){Cmd $o 'state';Parse ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim())}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Dialog($o,$title){for($i=0;$i -lt 40;$i++){$d=[NativePrivWin]::FindWindowW('#32770',$title);if($d -ne 0){$pid2=0;[void][NativePrivWin]::GetWindowThreadProcessId($d,[ref]$pid2);if($pid2 -eq $o.p.Id){return $d}};Start-Sleep -Milliseconds 150};throw "Owned dialog '$title' not found."}
function Click($d,$id){[void][NativePrivWin]::SendMessageW([NativePrivWin]::GetDlgItem($d,$id),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300}
function Text($d,$id){$s=New-Object Text.StringBuilder 256;[void][NativePrivWin]::GetWindowTextW([NativePrivWin]::GetDlgItem($d,$id),$s,256);$s.ToString()}
function Wait-Clear($o,$kinds){for($i=0;$i -lt 40;$i++){$t=(Tools $o).clearData;if($t -like "cleared:${kinds}:*" -or $t -like "failed:*"){return $t};Start-Sleep -Milliseconds 250};(Tools $o).clearData}
$port=Free-Port;$serverLog=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-storage-requests-'+[guid]::NewGuid().ToString('N')+'.txt')
$server=Start-Job -ArgumentList $port,$serverLog -ScriptBlock{param($port,$serverLog);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$l2=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Parse('127.0.0.2'),$port);$l2.Start();$end=(Get-Date).AddMinutes(9);try{while((Get-Date) -lt $end){$lx=if($l.Pending()){$l}elseif($l2.Pending()){$l2}else{$null};if(!$lx){Start-Sleep -Milliseconds 20;continue};$c=$lx.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$cookie='';while($h=$r.ReadLine()){if($h -match '^Cookie:\s*(.*)'){$cookie=$Matches[1]}};$path=($line -split ' ')[1];$extra='';$type='text/html'
 $seen=if($cookie -match 'sec=([A-Za-z0-9]+)'){$Matches[1]}else{'none'};for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($serverLog,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(("$path cookie=$seen")+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}}
 if($path -like '/set?v=*'){$v=$path.Substring(7);$extra="Set-Cookie: sec=$v; Path=/; Max-Age=3600`r`n";$body="<!doctype html><title>set:$v</title>"}
 elseif($path -eq '/check'){$body="<!doctype html><title>seen:$seen</title>"}
 elseif($path -eq '/third-party-view'){$extra="Set-Cookie: sec=frame; Path=/; SameSite=None; Secure; Max-Age=60`r`n";$body="<!doctype html><title>f</title><script>parent.postMessage('frame:$seen','*')</script>"}
 elseif($path -eq '/embed'){$body="<!doctype html><title>waiting</title><script>onmessage=e=>{document.title=e.data};</script><iframe src='http://127.0.0.1:$port/same-view'></iframe><iframe src='http://127.0.0.2:$port/third-party-view'></iframe>"}
 else{$body='<!doctype html><title>home</title>'}
 $b=[Text.Encoding]::UTF8.GetBytes($body);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`n${extra}Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop();$l2.Stop()}}
function Title($o,[string]$prefix,[int]$seconds=10){for($i=0;$i -lt $seconds*5;$i++){$o.p.Refresh();$t=$o.p.MainWindowTitle;if($t -like "$prefix*"){return ($t -split ' - ')[0]};Start-Sleep -Milliseconds 200};($o.p.MainWindowTitle -split ' - ')[0]}
try{
 $A="http://127.0.0.1:$port";$B="http://127.0.0.2:$port";$secretN='n'+[guid]::NewGuid().ToString('N').Substring(0,12);$secretP='p'+[guid]::NewGuid().ToString('N').Substring(0,12)
 $dataN=New-Data
 # Normal window: set, control read, third-party frame observation.
 $o=Start-Owned $dataN
 Cmd $o "navigate-active:$A/set?v=$secretN";[void](Title $o 'set:')
 Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'same-site control: a normal window reads back its own cookie' ($seen -eq "seen:$secretN") $seen
 Cmd $o "navigate-active:$B/set?v=$secretN";[void](Title $o 'set:')
 Cmd $o "navigate-active:$A/embed"
 for($i=0;$i -lt 75 -and -not ((Test-Path $serverLog) -and (Select-String -Path $serverLog -Pattern '^/third-party-view' -Quiet) -and (Select-String -Path $serverLog -Pattern '^/same-view' -Quiet));$i++){Start-Sleep -Milliseconds 200}
 $sameLine=@(Get-Content $serverLog|?{$_ -like '/same-view*'})|Select-Object -Last 1;$same=if($sameLine){($sameLine -split 'cookie=')[1]}else{'no-request'}
 Check 'same-site frame control: an embedded same-site frame carries the cookie' ($same -eq $secretN) $same
 # The server saw the frame request itself: its Cookie header is the exact observation of what the engine sent.
 $frameLine=@(Get-Content $serverLog|?{$_ -like '/third-party-view*'})|Select-Object -Last 1;$frame=if($frameLine){($frameLine -split 'cookie=')[1]}else{'no-request'}
 $frameClass=if($frame -eq $secretN){'shared with the embedding site'}elseif($frame -eq 'none'){'not shared (blocked or partitioned)'}elseif($frame -eq 'no-request'){'frame request never reached the server'}else{"unclassified ($frame)"}
 $checks.Add(@{name='third-party frame cookie visibility recorded (engine policy, not asserted)';success=$true;value="$frameClass; frame request carried cookie '$frame'"})
 Stop-Owned $o
 # Restart of the same normal profile: persistence control.
 $o=Start-Owned $dataN;Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'persistence control: the cookie survives a normal restart' ($seen -eq "seen:$secretN") $seen
 Stop-Owned $o
 # Private window of the same data folder: profile boundary.
 $o=Start-Owned $dataN -Private;Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'profile boundary: a private window does not see the normal profile cookie' ($seen -eq 'seen:none') $seen
 Cmd $o "navigate-active:$A/set?v=$secretP";[void](Title $o 'set:');Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'private control: a private window reads back its own cookie' ($seen -eq "seen:$secretP") $seen
 Stop-Owned $o
 # Next private window: last private close removed the session.
 $o=Start-Owned $dataN -Private;Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'last private close: the next private window does not see the previous private cookie' ($seen -eq 'seen:none') $seen
 Stop-Owned $o
 # The normal profile must not have received the private cookie.
 $o=Start-Owned $dataN;Cmd $o "navigate-active:$A/check";$seen=Title $o 'seen:'
 Check 'profile boundary (reverse): the normal profile never receives the private cookie' ($seen -eq "seen:$secretN") $seen
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue;Remove-Item $serverLog -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and loopback origins only. Unique per-run secrets. Asserted: same-site control, persistence across restart, normal/private profile boundary in both directions, last private close. Recorded only: third-party frame cookie visibility. Partitioned-storage APIs, fingerprint consistency and WPT-style delegated storage access are not covered.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success