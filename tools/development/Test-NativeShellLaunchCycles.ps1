[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Cycles=24)
# Repeated launch and exit on one OWNED disposable profile (loopback pages only), rotating three exits: a normal close, the shell process
# killed after its session was saved, and the shell killed 0.3-2.5 s into startup while it restores the session. Only the owned Raijin
# process (and, for cleanup, processes running against the owned user-data-dir) is ever stopped.
# Per launch: a window appears, the shell answers commands (no hang), it is still running 5 s later (no restart loop), and no tab is
# lost: every page opened before is in the current session or in an archived session that is offered (newest 8). After every exit,
# no WebView2 process of the owned profile is left behind. Resource growth: launch time, shell handles and private memory, profile size.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/cycles-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>page$path</title><p>page$path</p><script>setInterval(()=>document.title='page$path',1000)</script>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd($p,[string]$t,[int]$ms=5000){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt $ms){Start-Sleep -Milliseconds 20};if(Test-Path $f){Remove-Item $f -EA SilentlyContinue;return -1};[int]$w.ElapsedMilliseconds}
function Owned{@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' OR Name='RaijinNative.exe'"|?{$_.CommandLine -and $_.CommandLine.IndexOf($data,[StringComparison]::OrdinalIgnoreCase) -ge 0})}
function Launch{$w=[Diagnostics.Stopwatch]::StartNew();$q=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;for($i=0;$i -lt 150;$i++){Start-Sleep -Milliseconds 100;$q.Refresh();if($q.MainWindowHandle -ne 0 -or $q.HasExited){break}};$q|Add-Member NoteProperty LaunchMs ([int]$w.ElapsedMilliseconds);$q}
function Saved{$t='';foreach($f in @(Get-ChildItem $data -Filter 'native-session*.v1' -File -EA SilentlyContinue)){$t+=[IO.File]::ReadAllText($f.FullName)};$t}
function Offered{$names=@(Get-ChildItem $data -Filter 'native-session-recovered-*.v1' -File -EA SilentlyContinue|Sort-Object {[decimal](($_.Name -split '-')[3])} -Descending|Select -First 8);$cur=Join-Path $data 'native-session.v1';$t=if(Test-Path $cur){[IO.File]::ReadAllText($cur)}else{''};foreach($f in $names){$t+=[IO.File]::ReadAllText($f.FullName)};$t}
$checks=[Collections.Generic.List[object]]::new();$rows=[Collections.Generic.List[object]]::new()
function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null;$fail=@{window=0;hang=0;loop=0;lost=0;orphans=0;hidden=0}
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Launch;Start-Sleep 3;[void](Cmd $p "navigate-active:$base/a");foreach($u in 'b','c'){Add-Content (Join-Path $data open.txt) "$base/$u"};Start-Sleep 14
 $expected=@("$base/a","$base/b","$base/c");$s0=Saved;Check 'the first session with three pages is saved' (@($expected|?{$s0 -notlike "*$_*"}).Count -eq 0) ''
 for($k=1;$k -le $Cycles;$k++){
  $mode=@('close','kill-saved','kill-startup')[$k%3]
  # kill-startup first ends the running instance normally (that close is checked like any other), then kills the next one while it restores.
  if($mode -ne 'kill-saved'){[void]$p.CloseMainWindow();if(!$p.WaitForExit(20000)){$fail.hang++;$p.Kill()}}
  elseif($mode -eq 'kill-saved'){Start-Sleep 12;$p.Kill()}
  $w=[Diagnostics.Stopwatch]::StartNew();while(@(Owned).Count -and $w.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 250};$left=@(Owned)
  if($left.Count){$fail.orphans++;$left|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};Start-Sleep 1}
  $p=Launch
  if($mode -eq 'kill-startup'){Start-Sleep -Milliseconds (Get-Random -Minimum 300 -Maximum 2500);try{$p.Kill()}catch{};$w=[Diagnostics.Stopwatch]::StartNew();while(@(Owned).Count -and $w.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 250};$left=@(Owned);if($left.Count){$fail.orphans++;$left|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};Start-Sleep 1};$p=Launch}
  if($p.MainWindowHandle -eq 0){$fail.window++}
  Start-Sleep 5;$p.Refresh();if($p.HasExited){$fail.loop++;$p=Launch;Start-Sleep 5}
  $rt=Cmd $p 'state';if($rt -lt 0 -or $rt -gt 3000){$fail.hang++}
  $all=Saved;$miss=@($expected|?{$all -notlike "*$_*"});if($miss.Count){$fail.lost++}
  $off=Offered;$hidden=@($expected|?{$off -notlike "*$_*"});if($hidden.Count -and !$miss.Count){$fail.hidden++}
  $p.Refresh();$tree=@(Tree $p.Id|%{Get-Process -Id $_ -EA SilentlyContinue});$size=(Get-ChildItem $data -Recurse -File -EA SilentlyContinue|Measure Length -Sum).Sum
  $archives=@(Get-ChildItem $data -Filter 'native-session-recovered-*.v1' -File).Count
  $rows.Add([ordered]@{cycle=$k;exit=$mode;launchMs=$p.LaunchMs;stateMs=$rt;handles=$p.HandleCount;shellPrivateMB=[math]::Round($p.PrivateMemorySize64/1MB,1);treePrivateMB=[math]::Round(($tree|Measure PrivateMemorySize64 -Sum).Sum/1MB,1);profileMB=[math]::Round($size/1MB,1);archives=$archives;missing=($miss -join ' ');notOffered=($hidden -join ' ')})
  Write-Host ("cycle {0} {1}: launch {2} ms, state {3} ms, archives {4}, missing [{5}] not offered [{6}]" -f $k,$mode,$p.LaunchMs,$rt,$archives,($miss -join ' '),($hidden -join ' '))
 }
 Check 'every launch shows a window' ($fail.window -eq 0) "$($fail.window) without a window"
 Check 'the shell answers within 3 s after every launch and closes normally (no hang)' ($fail.hang -eq 0) "$($fail.hang) hangs"
 Check 'Raijin never exits on its own after a launch (no restart or crash loop)' ($fail.loop -eq 0) "$($fail.loop) exits"
 Check 'no page is ever lost: each is in the session or an archived session' ($fail.lost -eq 0) "$($fail.lost) cycles with a missing page"
 Check 'every page stays reachable: in the session or an archive the dialog offers (newest 8)' ($fail.hidden -eq 0) "$($fail.hidden) cycles with a page only in an unoffered archive"
 Check 'no WebView2 process of the profile is left behind after any exit' ($fail.orphans -eq 0) "$($fail.orphans) exits left processes"
 $first=@($rows|Select -First 6);$last=@($rows|Select -Last 6);$avg={param($r,$f)($r|%{[double]$_.$f}|Measure -Average).Average}
 $h0=& $avg $first 'handles';$h1=& $avg $last 'handles';$m0=& $avg $first 'treePrivateMB';$m1=& $avg $last 'treePrivateMB';$l0=& $avg $first 'launchMs';$l1=& $avg $last 'launchMs'
 Check 'no growth across launches: shell handles, private memory and launch time stay within 25 %' ($h1 -le $h0*1.25 -and $m1 -le $m0*1.25 -and $l1 -le [Math]::Max($l0*1.25,$l0+300)) ("handles {0:N0}->{1:N0}, tree MB {2:N0}->{3:N0}, launch ms {4:N0}->{5:N0}" -f $h0,$h1,$m0,$m1,$l0,$l1)
 $pr=@($rows|%{[double]$_.profileMB});Check 'the profile does not keep growing (last size within 20 MB of the cycle-6 size)' ($pr[-1] -le $pr[5]+20) ("{0} MB at cycle 6, {1} MB at the end" -f $pr[5],$pr[-1])
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)}catch{}};Owned|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 9){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;profile=$data;checks=$checks.ToArray();cycles=$rows.ToArray();failure=$failure}|ConvertTo-Json -Depth 5|Set-Content $Output}
