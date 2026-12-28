[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Network failure and recovery: the site's server goes away (connection refused) and comes back, and a server that answers only after
# several seconds. The browser must stay responsive, never leave a tab stuck "loading", show the failure, load the page again on retry,
# and keep the tabs for the next start. Owned profile, loopback servers only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$dbg=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/netrecovery-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port,$delayMs);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$open=[Collections.Generic.List[object]]::new()
 try{while($true){if($l.Pending()){$open.Add([pscustomobject]@{c=$l.AcceptTcpClient();t=[DateTime]::UtcNow})};[void]$open.RemoveAll({param($o)if(!$o.c.Connected -or ([DateTime]::UtcNow-$o.t).TotalSeconds -gt 60){$o.c.Close();$true}else{$false}});$o=$open.Find({param($o)$o.c.GetStream().DataAvailable});if(!$o){Start-Sleep -Milliseconds 3;continue};[void]$open.Remove($o);$c=$o.c
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];if($path -like '/slow*'){Start-Sleep -Milliseconds $delayMs};$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>ok$path</title><p id=ok>OK$path</p>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
$script:id=0
function Targets{try{(Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 5)|%{$_}|?{$_.type -eq 'page'}}catch{@()}} # the callers retry within their own time limits
function Eval($t,[string]$e){$ws=[Net.WebSockets.ClientWebSocket]::new();[void]$ws.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id++
 $m=@{id=$script:id;method='Runtime.evaluate';params=@{expression=$e;returnByValue=$true}}|ConvertTo-Json -Compress;$b=[Text.Encoding]::UTF8.GetBytes($m);[void]$ws.SendAsync([ArraySegment[byte]]::new($b),'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $buf=New-Object byte[] 65536;while($true){$ms=New-Object IO.MemoryStream;do{$r=$ws.ReceiveAsync([ArraySegment[byte]]::new($buf),[Threading.CancellationToken]::None).GetAwaiter().GetResult();$ms.Write($buf,0,$r.Count)}until($r.EndOfMessage);$j=[Text.Encoding]::UTF8.GetString($ms.ToArray())|ConvertFrom-Json;if($j.id -eq $script:id){$ws.Dispose();return $j.result.result.value}}}
function Shows([string]$path){foreach($t in @(Targets)){try{if((Eval $t "document.getElementById('ok')?.textContent||''") -eq "OK$path"){return $true}}catch{}};$false}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20};$w.ElapsedMilliseconds}
function Tabs{[void](Cmd 'state');Start-Sleep -Milliseconds 300;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*'})}
function Launch{$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg";$q=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null;for($i=0;$i -lt 120;$i++){Start-Sleep -Milliseconds 100;$q.Refresh();if($q.MainWindowHandle -ne 0){break}};Start-Sleep 2;$q}
function Stop-Owned($q){try{Stop-NativeFixture $q $data;[void]$q.WaitForExit(15000)}catch{};foreach($i in (Tree $q.Id)|Sort -Descending){Stop-Process -Id $i -Force -ErrorAction SilentlyContinue}}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
function Until([scriptblock]$cond,[int]$ms){$w=[Diagnostics.Stopwatch]::StartNew();while($w.ElapsedMilliseconds -lt $ms){if(& $cond){return [int]$w.ElapsedMilliseconds};Start-Sleep -Milliseconds 200};-1}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,8000;Start-Sleep 1
 $p=Launch;[void](Cmd "navigate-active:$base/a");$t=Until {Shows '/a'} 10000;Check 'the site loads while its server is up' ($t -ge 0) "$t ms"
 Stop-Job $server;Remove-Job $server;$server=$null;Start-Sleep 1
 [void](Cmd "navigate-active:$base/b");Start-Sleep 5
 $tabs=Tabs;$active=$tabs|?{$_ -like '*active=True*'}
 Check 'with the server gone the page shows the failure, not the site' (!(Shows '/b')) ''
 Check 'the failed tab is not left loading' ($active -match 'loading=false') ([regex]::Match("$active",'loading=\w+').Value)
 $rt=Cmd 'state';Check 'the browser answers promptly while the network is down' ($rt -le 1500) "$rt ms"
 Add-Content (Join-Path $data open.txt) "$base/c";Start-Sleep 5;$tabs=Tabs;Check 'a tab opened while the network is down is kept' (@($tabs).Count -ge 2) "$(@($tabs).Count) tabs"
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,8000;Start-Sleep 2
 [void](Cmd 'select:0');Start-Sleep 1;[void](Cmd "navigate-active:$base/b");$t=Until {Shows '/b'} 10000;Check 'after the server returns, retrying loads the page' ($t -ge 0) "$t ms"
 [void](Cmd 'select:1');Start-Sleep 1;[void](Cmd "navigate-active:$base/c");$t=Until {Shows '/c'} 10000;Check 'the other failed tab loads on retry too' ($t -ge 0) "$t ms"
 [void](Cmd "navigate-active:$base/slow");Start-Sleep 1;$rts=@(1..4|%{Cmd 'state';Start-Sleep -Milliseconds 500});$max=($rts|Measure -Maximum).Maximum
 Check 'while a slow server holds the page, the browser stays responsive' ($max -le 1500) "max $max ms"
 $t=Until {Shows '/slow'} 15000;Check 'the slow page arrives and is shown' ($t -ge 0) "$t ms after the check started"
 Stop-Owned $p;$p=$null;Start-Sleep 2
 $p=Launch;Start-Sleep 3;$tabs=Tabs;$urls=($tabs|%{[regex]::Match($_,'url=([^;]*)').Groups[1].Value}) -join ' '
 $sess=Get-Content (Join-Path $data native-session.v1) -Raw -ErrorAction SilentlyContinue
 Check 'after a restart both tabs come back' (@($tabs).Count -ge 2 -and $sess -match '/b' -and ($sess -match '/slow' -or $sess -match '/c')) "$(@($tabs).Count) tabs"
}finally{if($p){Stop-Owned $p};if($server){Stop-Job $server;Remove-Job $server}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$(if(@($checks|?{!$_.success}).Count){'check failed'}else{$null})}|ConvertTo-Json -Depth 4|Set-Content $Output}
