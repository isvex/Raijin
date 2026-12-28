[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A page that hangs its renderer (an endless script loop) on an OWNED disposable profile, loopback pages only. The hung page is on
# 127.0.0.1 and the healthy one on localhost, so they are different sites with different renderers. Checks: the browser keeps answering
# while the page spins; the other tab keeps working; leaving the hung page by navigating loads the new page; closing a hung tab
# stops its renderer's CPU use; the window closes normally with a page hung and leaves no process behind; the tabs come back.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$dbg=FreePort;$hang="http://127.0.0.1:$port";$okBase="http://localhost:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/pagehang-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::IPv6Any,$port);$l.Server.DualMode=$true;$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 $html=if($path -like '/oom*'){"<!doctype html><title>oom</title><script>const a=[];setInterval(()=>{for(let i=0;i<40;i++)a.push(new Array(1e6).fill(Math.random()))},40)</script>"}elseif($path -like '/hang*'){"<!doctype html><title>hang</title><p>spinning</p><script>setTimeout(()=>{for(;;){}},300)</script>"}else{"<!doctype html><title>ok$path</title><p id=ok>OK$path</p>"}
 $b=[Text.Encoding]::UTF8.GetBytes($html);$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Pages{try{@((Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 5)|%{$_}|?{$_.type -eq 'page'})}catch{@()}}
function Eval($t,[string]$e,[int]$ms=4000){$w=[Net.WebSockets.ClientWebSocket]::new();try{$cts=[Threading.CancellationTokenSource]::new($ms);[void]$w.ConnectAsync([Uri]$t.webSocketDebuggerUrl,$cts.Token).GetAwaiter().GetResult()
 $m=@{id=1;method='Runtime.evaluate';params=@{expression=$e;returnByValue=$true}}|ConvertTo-Json -Compress;$b=[Text.Encoding]::UTF8.GetBytes($m);[void]$w.SendAsync([ArraySegment[byte]]::new($b),'Text',$true,$cts.Token).GetAwaiter().GetResult()
 $buf=New-Object byte[] 65536;while($true){$ms2=New-Object IO.MemoryStream;do{$r=$w.ReceiveAsync([ArraySegment[byte]]::new($buf),$cts.Token).GetAwaiter().GetResult();$ms2.Write($buf,0,$r.Count)}until($r.EndOfMessage);$j=[Text.Encoding]::UTF8.GetString($ms2.ToArray())|ConvertFrom-Json;if($j.id -eq 1){return $j.result.result.value}}}catch{return $null}finally{$w.Dispose()}}
function Shows([string]$path){foreach($t in @(Pages|?{$_.url -like "$okBase$path*"})){if((Eval $t "document.getElementById('ok')?.textContent||''") -eq "OK$path"){return $true}};$false}
function Cmd([string]$t,[int]$ms=5000){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt $ms){Start-Sleep -Milliseconds 20};if(Test-Path $f){Remove-Item $f -EA SilentlyContinue;return -1};[int]$w.ElapsedMilliseconds}
function Tabs{[void](Cmd 'state');Start-Sleep -Milliseconds 300;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*'})}
function Owned{@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' OR Name='RaijinNative.exe'"|?{$_.CommandLine -and $_.CommandLine.IndexOf($data,[StringComparison]::OrdinalIgnoreCase) -ge 0})}
function Renderers{@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"|?{$_.CommandLine -match '--type=renderer' -and $_.CommandLine.IndexOf($data,[StringComparison]::OrdinalIgnoreCase) -ge 0}|%{Get-Process -Id $_.ProcessId -EA SilentlyContinue})}
function Busy{$a=@{};foreach($r in Renderers){$a[$r.Id]=$r.TotalProcessorTime.TotalMilliseconds};Start-Sleep 2;$max=0;foreach($r in Renderers){if($a.ContainsKey($r.Id)){$d=($r.TotalProcessorTime.TotalMilliseconds-$a[$r.Id])/2000;if($d -gt $max){$max=$d}}};[math]::Round($max,2)}
function Launch{$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg";$q=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null;for($i=0;$i -lt 120;$i++){Start-Sleep -Milliseconds 100;$q.Refresh();if($q.MainWindowHandle -ne 0){break}};Start-Sleep 3;$q}
function Until([scriptblock]$cond,[int]$ms){$w=[Diagnostics.Stopwatch]::StartNew();while($w.ElapsedMilliseconds -lt $ms){if(& $cond){return [int]$w.ElapsedMilliseconds};Start-Sleep -Milliseconds 300};-1}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Launch;[void](Cmd "navigate-active:$okBase/one");$t=Until {Shows '/one'} 15000;Check 'the healthy page loads' ($t -ge 0) "$t ms"
 Add-Content (Join-Path $data open.txt) "$hang/hang";Start-Sleep 4;[void](Cmd 'select:1');Start-Sleep 3
 $cpu=Busy;Check 'the hung page really spins a renderer at full speed' ($cpu -ge 0.6) "busiest renderer $cpu cores"
 $rts=@(1..6|%{Cmd 'state';Start-Sleep -Milliseconds 700});$max=($rts|Measure -Maximum).Maximum
 Check 'the browser keeps answering while the active page is hung' (@($rts|?{$_ -lt 0}).Count -eq 0 -and $max -le 1500) "max $max ms"
 [void](Cmd 'select:0');Start-Sleep 1;[void](Cmd "navigate-active:$okBase/two");$t=Until {Shows '/two'} 15000
 Check 'the other tab keeps working (new page loads and runs script)' ($t -ge 0) "$t ms"
 [void](Cmd 'select:1');Start-Sleep 1;[void](Cmd "navigate-active:$okBase/three");$t=Until {Shows '/three'} 30000
 Check 'navigating away from the hung page loads the new page' ($t -ge 0) "$t ms"
 Add-Content (Join-Path $data open.txt) "$hang/hang2";Start-Sleep 4;$n=@(Tabs).Count;[void](Cmd "select:$($n-1)");Start-Sleep 3;$before=Busy
 $rc=Cmd "close:$($n-1)";Start-Sleep 4;$after=Busy;$n2=@(Tabs).Count
 Check 'closing a hung tab removes it and stops its CPU use' ($rc -ge 0 -and $n2 -eq $n-1 -and $before -ge 0.6 -and $after -lt 0.3) "tabs $n->$n2, busiest renderer $before -> $after cores"
 # Memory exhaustion: a page allocates until its renderer runs out of memory and dies (a real out-of-memory failure, normal build).
 Add-Content (Join-Path $data open.txt) "$hang/oom";Start-Sleep 3;$n=@(Tabs).Count;[void](Cmd "select:$($n-1)")
 $gone=Until {@(Pages|?{$_.url -like "$hang/oom*"}).Count -eq 0 -or !(Eval (Pages|?{$_.url -like "$hang/oom*"}|Select -First 1) '1' 1500)} 60000
 $p.Refresh();$rt=Cmd 'state'
 Check 'a page that runs out of memory: the browser survives and keeps answering' (!$p.HasExited -and $rt -ge 0 -and $rt -le 1500 -and $gone -ge 0) "renderer gone after $gone ms, state $rt ms"
 [void](Cmd 'select:0');Start-Sleep 1;[void](Cmd "navigate-active:$okBase/four");$t=Until {Shows '/four'} 15000
 [void](Cmd "select:$($n-1)");Start-Sleep 1;[void](Cmd "navigate-active:$okBase/five");$t2=Until {Shows '/five'} 15000
 Check 'after the out-of-memory failure the other tab works and the failed tab loads a page again' ($t -ge 0 -and $t2 -ge 0) "other $t ms, failed tab $t2 ms"
 Add-Content (Join-Path $data open.txt) "$hang/hang3";Start-Sleep 4;$n=@(Tabs).Count;[void](Cmd "select:$($n-1)");Start-Sleep 13
 $w=[Diagnostics.Stopwatch]::StartNew();[void]$p.CloseMainWindow();$closed=$p.WaitForExit(20000);$ms=[int]$w.ElapsedMilliseconds
 $w=[Diagnostics.Stopwatch]::StartNew();while(@(Owned).Count -and $w.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 250};$left=@(Owned).Count
 Check 'the window closes normally with a hung page open and leaves no process behind' ($closed -and $left -eq 0) "closed=$closed in $ms ms, left $left"
 if(!$closed){$p.Kill()};Owned|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue}
 $sess=[IO.File]::ReadAllText((Join-Path $data native-session.v1));$p=Launch;Start-Sleep 3;$tabs=Tabs;$rt=Cmd 'state'
 Check 'after a restart the tabs are back and the browser answers (the hung page is the active one again)' ($tabs.Count -ge 3 -and $sess -like '*hang3*' -and $rt -ge 0 -and $rt -le 1500) "$($tabs.Count) tabs, state $rt ms"
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)}catch{}};Owned|%{Stop-Process -Id $_.ProcessId -Force -EA SilentlyContinue};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 10){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
