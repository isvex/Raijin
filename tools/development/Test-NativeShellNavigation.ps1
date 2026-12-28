[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-navigation-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$silentPort=Free-Port;$debug=Free-Port
$server=Start-Job -ArgumentList $port,$root -ScriptBlock {
 param($port,$root)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 [IO.File]::WriteAllText((Join-Path $root ready.txt),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{
   $s=$c.GetStream();$s.ReadTimeout=2000;$first=$s.ReadByte()
   if($first -eq 22){[IO.File]::AppendAllText((Join-Path $root tls.txt),"TLS attempt`n");continue}
   if($first -lt 0){continue}
   $r=[IO.StreamReader]::new($s);$line=[char]$first+$r.ReadLine();while($r.ReadLine()){}
   [IO.File]::AppendAllText((Join-Path $root requests.txt),($line+"`n"))
   $status='200 OK';$extra=''
   if($line -like '* /redirect *'){$status='302 Found';$extra="Location: http://native-public.test:$port/redirect-target`r`n"}
   $body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned navigation fixture</title><h1>Local fixture</h1>')
   $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`n${extra}Content-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
   $s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
  }catch{}finally{$c.Dispose()}
 }}finally{$l.Stop()}
}
$silent=Start-Job -ArgumentList $silentPort,$root -ScriptBlock {
 param($port,$root)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 [IO.File]::WriteAllText((Join-Path $root silent-ready.txt),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{[IO.File]::AppendAllText((Join-Path $root silent.txt),"connected`n");Start-Sleep -Seconds 9}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$failure=$null
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Log($name){$file=Join-Path $root $name;if(Test-Path $file){Get-Content $file -Raw}else{''}}
try{
 for($i=0;$i -lt 40 -and (!(Test-Path (Join-Path $root ready.txt)) -or !(Test-Path (Join-Path $root silent-ready.txt)));$i++){Start-Sleep -Milliseconds 250}
 Check 'owned HTTP and silent TLS fixtures ready' ((Test-Path (Join-Path $root ready.txt)) -and (Test-Path (Join-Path $root silent-ready.txt))) 'loopback listeners; no trusted certificate or public contact'
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --host-resolver-rules=`"MAP native-public.test 127.0.0.1`" --no-proxy-server"
 $mode=if($InPrivate){@('--inprivate')}else{@()}
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){throw 'Navigation fixture JavaScript failed.'};$r.result.result.value}
 function State{[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),'state');Start-Sleep -Milliseconds 500;Log native-state.txt}
 function Local{[void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/fixture"});Start-Sleep -Seconds 1}
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 Check 'initial native document ready' ((Eval 'document.title') -eq 'New tab') 'startup registration complete'
 Check 'navigation event registration succeeds before browsing' ((Log security-checks.txt) -match 'navigation-boundaries=true') 'mandatory COM event registration'
 Local
 Check 'loopback HTTP navigation remains available' ((Eval 'document.title') -eq 'Owned navigation fixture') 'actual loopback response'
 [void](Eval "location.href='http://native-public.test:$port/direct-target';true");Start-Sleep -Seconds 1
 Check 'public HTTP GET canceled before document request' ((Log requests.txt) -notmatch '/direct-target') (Log requests.txt)
 Check 'canceled GET retains committed local document' ((Eval 'document.title') -eq 'Owned navigation fixture') 'no replacement content'
 Check 'public HTTP warning state retained' ((State) -match 'httpBlocked=true') 'read-only owned fixture state'
 Local
 $js="{const f=document.createElement('form');f.method='POST';f.action='http://native-public.test:$port/post-target';const x=document.createElement('input');x.name='owned';x.value='fixture';f.append(x);document.body.append(f);f.submit()}"
 [void](Eval $js);Start-Sleep -Seconds 1
 Check 'public POST sends no HTTP request or body' ((Log requests.txt) -notmatch '/post-target') (Log requests.txt)
 Check 'POST is held without HTTPS GET replay' ((State) -match 'httpBlocked=true' -and !(Test-Path (Join-Path $root tls.txt))) 'no TLS attempt and no HTTP request'
 Local
 [void](Eval "{const f=document.createElement('iframe');f.src='http://native-public.test:$port/frame-target';document.body.append(f)}");Start-Sleep -Seconds 1
 Check 'embedded public HTTP document stopped at request boundary' ((Log requests.txt) -notmatch '/frame-target' -and (Log security-checks.txt) -match 'http-document-held=true') 'actual iframe navigation; no plaintext document request'
 Local
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/redirect"});Start-Sleep -Seconds 1
 Check 'local to public HTTP redirect canceled before request' ((Log requests.txt) -match '/redirect ' -and (Log requests.txt) -notmatch '/redirect-target') (Log requests.txt)
 # An owned synthetic HTTPS redirect exercises the engine event path. It does
 # not claim successful TLS; the separate security suite tests real certificates.
 Local
 [void](Cdp $socket ([ref]$id) Fetch.enable @{patterns=@(@{urlPattern='https://native-public.test/*';resourceType='Document';requestStage='Request'})})
 $bytes=[Text.Encoding]::UTF8.GetBytes('{"id":9000,"method":"Page.navigate","params":{"url":"https://native-public.test/owned-redirect"}}')
 [void]$socket.SendAsync([ArraySegment[byte]]$bytes,[Net.WebSockets.WebSocketMessageType]::Text,$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $paused=$null;$limit=[Threading.CancellationTokenSource]::new(10000)
 try{while(!$paused){$buffer=New-Object byte[] 65536;$received=$socket.ReceiveAsync([ArraySegment[byte]]$buffer,$limit.Token).GetAwaiter().GetResult();$packet=[Text.Encoding]::UTF8.GetString($buffer,0,$received.Count)|ConvertFrom-Json;if($packet.method -eq 'Fetch.requestPaused'){$paused=$packet.params.requestId}}}finally{$limit.Dispose()}
 [void](Cdp $socket ([ref]$id) Fetch.fulfillRequest @{requestId=$paused;responseCode=302;responseHeaders=@(@{name='Location';value="http://native-public.test:$port/downgrade-target"});body=''})
 Start-Sleep -Seconds 1
 [void](Cdp $socket ([ref]$id) Fetch.disable)
 Check 'HTTPS to HTTP downgrade redirect canceled before request' ((Log requests.txt) -notmatch '/downgrade-target' -and (State) -match 'httpBlocked=true') 'owned intercepted HTTPS redirect; actual HTTP listener'
 Local
 Check 'new navigation clears stale blocked decision' ((State) -notmatch 'httpBlocked=true') 'matching new local document'
 # The established host open.txt channel issues GET navigation. No fixture
 # command grants HTTP exceptions, permission, capture or foreground activation.
 Add-Content -LiteralPath (Join-Path $root open.txt) "http://native-public.test:$port/upgrade-target"
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $root tls.txt));$i++){Start-Sleep -Milliseconds 250}
 Start-Sleep -Seconds 1
 Check 'host-issued public HTTP GET tries TLS first' (Test-Path (Join-Path $root tls.txt)) 'real TLS ClientHello; listener intentionally closes handshake'
 Check 'failed HTTPS never falls back to HTTP' ((Log requests.txt) -notmatch '/upgrade-target' -and (Log security-checks.txt) -match 'https-failed-http-held=true') (Log security-checks.txt)
 Add-Content -LiteralPath (Join-Path $root open.txt) "http://native-public.test:$silentPort/timeout-target"
 Start-Sleep -Seconds 7
 Check 'unresponsive HTTPS attempt stops after bounded wait' ((Log security-checks.txt) -match 'https-timeout-http-held=true' -and (State) -match 'httpBlocked=true;httpUpgrade=false') '5-second deadline; silent loopback listener'
 Check 'no HTTP exception created by tests or failures' ((State) -notmatch 'httpExceptions=[1-9]') 'all tabs have zero exceptions'
 Check 'all navigation cancellation calls succeeded' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 if($p -and !$p.HasExited){Stop-NativeFixture $p $root;if(!$p.WaitForExit(10000)){foreach($child in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 Stop-Job $server,$silent;Remove-Job $server,$silent
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;noWindowUi=$true;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profiles and loopback listeners, public-name resolver maps, read-only native state, DevTools navigation and synthetic HTTPS redirect. No foreground activation, permission/HTTP allowance, picker interaction, trusted certificate, live-site coverage or full parity claim.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
