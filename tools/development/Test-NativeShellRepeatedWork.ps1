[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Repeated-work optimizations (2026-11-17): the document-start policy script is converted once per engine while every tab still
# registers it, and the 10 s session save skips an unchanged session yet saves every change. Checks: one conversion for several
# tabs; idle sweeps skip; navigation, pinning and closing are saved within a sweep; a write that fails while the session file is
# locked is retried once it is free (the skip never hides a failed save); closing the window saves the final state.
# Owned disposable profile, loopback fixture pages only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-repeated-work-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data)
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
$server=Start-Job -ArgumentList $port -ScriptBlock {param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){}
  $path=($line -split ' ')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Page $($path.Trim('/'))</title>$path");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value="$v"});if(-not $ok){throw "Failed: $n ($v)"}}
function Cmd($v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Counters{Cmd 'state';$m=@{};foreach($pair in (Get-Content (Join-Path $data native-policy-state.txt) -Raw).Trim() -split ';'){$k,$v=$pair -split '=',2;$m[$k]=[long]$v};$m}
function Saved{$f=Join-Path $data native-session.v1;if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
function WaitSaved([scriptblock]$cond,[int]$seconds=25){for($i=0;$i -lt $seconds*4;$i++){$t=Saved;if(& $cond $t){return $t};Start-Sleep -Milliseconds 250};Saved}
# Tabs are restored and saved only when "Continue where you left off" is on; the session file then follows every change.
[IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=true`n")
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state';break}catch{}}
 Cmd "navigate-active:$base/one";Add-Content (Join-Path $data open.txt) "$base/two`n$base/three";Start-Sleep 6
 $c=Counters
 Check 'every web tab registers the document-start policy, converted to UTF-16 only once' ($c.conversions -eq 1 -and $c.registrations -ge 3 -and $c.policyChars -gt 1000) "conversions=$($c.conversions) registrations=$($c.registrations) chars=$($c.policyChars)"
 $t=WaitSaved {param($x) $x.Contains("$base/one") -and $x.Contains("$base/two") -and $x.Contains("$base/three")}
 Check 'the open tabs are saved' ($t.Contains("$base/three")) ''
 $c1=Counters;Start-Sleep 22;$c2=Counters
 Check 'an unchanged session is not rebuilt at each sweep' ($c2.sessionSkips -ge $c1.sessionSkips+2 -and $c2.sessionWrites -eq $c1.sessionWrites) "skips $($c1.sessionSkips)->$($c2.sessionSkips) builds $($c1.sessionWrites)->$($c2.sessionWrites)"
 Cmd "navigate-active:$base/changed";$t=WaitSaved {param($x) $x.Contains("$base/changed")}
 Check 'a navigation is saved within a sweep' ($t.Contains("$base/changed")) ''
 Cmd 'pin:1';$t=WaitSaved {param($x) $x -match "tab`t1`t0`t\d+`t0`t$([regex]::Escape("$base/two"))"}
 Check 'pinning a tab is saved' ($t -match "tab`t1`t0`t\d+`t0`t$([regex]::Escape("$base/two"))") ''
 # A save that fails while the file is held is retried after it is released: the skip must not treat the failed state as saved.
 $lock=[IO.File]::Open((Join-Path $data native-session.v1),'Open','Read','None')
 try{Cmd "navigate-active:$base/during-lock";Start-Sleep 22;$t=[IO.StreamReader]::new($lock).ReadToEnd()}finally{$lock.Dispose()}
 Check 'while the session file is locked the change is not on disk' (!$t.Contains("$base/during-lock")) ''
 $t=WaitSaved {param($x) $x.Contains("$base/during-lock")}
 Check 'after the failed write the next sweep saves the change' ($t.Contains("$base/during-lock")) ''
 Cmd 'close:2';$t=WaitSaved {param($x) !$x.Contains("$base/three")}
 Check 'closing a tab is saved' (!$t.Contains("$base/three") -and $t.Contains("$base/during-lock")) ''
 Cmd "navigate-active:$base/final";Start-Sleep -Milliseconds 400;Stop-NativeFixture $p $data;[void]$p.WaitForExit(30000)
 $t=Saved;Check 'closing the window saves the final state at once' ($t.Contains("$base/final")) ''
}catch{$failure=$_.Exception.Message}finally{
 if($p -and !$p.HasExited){foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -ErrorAction SilentlyContinue}}
 Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray()}|ConvertTo-Json -Depth 4|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
if($failure){throw $failure}
