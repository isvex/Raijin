[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$BusyIframeCheck,[switch]$InPrivate,[switch]$NoWindowUi)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-documents-'+[guid]::NewGuid().ToString('N'))
$bin=Join-Path $root bin
[void][IO.Directory]::CreateDirectory((Join-Path $bin Assets))
foreach($name in @('RaijinNative.exe','WebView2Loader.dll','raijin_adblock.dll','native-binaries.json')){Copy-Item (Join-Path (Split-Path $NativeExe) $name) $bin}
$rules=@'
native.localhost##.specific
native.localhost##.card:has(.sponsor)
##.ad-banner-300x250
##.ad.addon
except.native.localhost#@#.ad-banner-300x250
@@||skip.native.localhost^$generichide
native.localhost##+js(no-fetch-if, /blocked-fetch)
native.localhost##+js(no-xhr-if, /blocked-xhr)
except.native.localhost#@#+js(no-fetch-if)
'@
$rulePath=Join-Path $bin Assets/UnifiedRules.txt
[IO.File]::WriteAllText($rulePath,$rules,[Text.UTF8Encoding]::new($false))
@{compiledSha256=(Get-FileHash $rulePath).Hash.ToLowerInvariant()}|ConvertTo-Json|Set-Content (Join-Path $bin Assets/UnifiedRules.provenance.json)
$listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$listener.Start();$port=$listener.LocalEndpoint.Port;$listener.Stop()
$server=Start-Job -ArgumentList $port -ScriptBlock {
 param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){}
 $body=if($line -match '(blocked-fetch|blocked-xhr)'){'NETWORK'}else{@'
<!doctype html><title>Native document fixture</title>
<script>window.earlyFetch=fetch('/blocked-fetch').then(r=>r.text());window.ytInitialPlayerResponse={adPlacements:[1],playerAds:[2],videoDetails:{title:'kept'}};window.parsed=JSON.parse('{"adSlots":[1],"ok":true}');</script>
<div class=specific>specific</div><div class="ad-banner-300x250">generic</div><div class="ad addon">compound</div><div class=card><span class=sponsor>relational</span></div>
<iframe src='/frame' id=frame></iframe>
'@}
 # A frame has the same fixtures but does not recursively create more frames.
 if($line -match 'GET /frame '){$body=$body.Replace("<iframe src='/frame' id=frame></iframe>",'')}
 if($line -match 'GET /busy-parent '){$body="<!doctype html><title>Owned busy iframe</title><iframe src='http://busy.other.localhost:$port/busy-frame'></iframe>"}
 if($line -match 'GET /busy-frame '){$body="<!doctype html><title>Owned loop</title><script>addEventListener('load',()=>{const c=new MessageChannel;c.port1.onmessage=()=>{const end=performance.now()+100;while(performance.now()<end){};c.port2.postMessage(0)};c.port2.postMessage(0)},{once:true});</script>"}
 if($line -match 'GET /quiet '){$body='<!doctype html><title>Owned quiet tab</title>Quiet'}
 $b=[Text.Encoding]::UTF8.GetBytes($body);$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`n$(if($line -match 'GET /strict '){"Content-Security-Policy: style-src 'self'`r`n"})Content-Type: text/html; charset=utf-8`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
 }catch{
  # Idle Chromium preconnections can time out without a request. Keep serving
  # later fixture requests instead of terminating the owned server job.
 }finally{$c.Dispose()}}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(-not $ok){throw "Failed: $name ($value)"}}
try{
 $debug=$port+1
 $isolation=if($BusyIframeCheck){' --site-per-process'}else{''}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --host-resolver-rules=`"MAP *.native.localhost 127.0.0.1,MAP native.localhost 127.0.0.1,MAP www.youtube.com 127.0.0.1,MAP busy.other.localhost 127.0.0.1`" --no-proxy-server$isolation"
 $hook=if($BusyIframeCheck -or $NoWindowUi){@('--test-open-file','--test-eager-home')}else{@()}
 $mode=if($InPrivate){@('--inprivate')}else{@()}
 # A returning user's profile: saved preferences mean no first-run Welcome screen (native UI, no web page to attach to).
 $prefs=Join-Path $root profile/native-preferences.v1
 if(!$InPrivate -and !(Test-Path $prefs)){[void][IO.Directory]::CreateDirectory((Join-Path $root profile));[IO.File]::WriteAllText($prefs,"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`n")}
 $p=Start-Process (Join-Path $bin RaijinNative.exe) -ArgumentList (@('--data-dir',('"'+(Join-Path $root profile)+'"'))+$hook+$mode+@("--open-url","http://native.localhost:$port/quiet")) -PassThru # Opened like a link from Windows (exe --open-url <link>): the new tab is native and starts no web engine by itself
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null
 $target=$null
 for($i=0;$i -lt 40 -and !$target;$i++){Start-Sleep -Milliseconds 500;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){
  Write-Host ('Native exited: '+$p.HasExited)
  Get-CimInstance Win32_Process|Where-Object {$_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine.Contains($root)}|Select-Object -ExpandProperty CommandLine|Write-Host
  if(!$NoWindowUi -and !$p.HasExited){$p.Refresh();$ui=[Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle);$ui.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)|ForEach-Object {$_.Current.Name}|Write-Host}
  throw 'No native WebView2 target'
 }
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true;awaitPromise=$true};if($r.result.exceptionDetails){throw ($r.result.exceptionDetails|ConvertTo-Json -Depth 5)};$r.result.result.value}
 function Go($hostName){[void](Cdp $socket ([ref]$id) Page.navigate @{url="http://${hostName}:$port/"});Start-Sleep -Seconds 3;Check ('loaded '+$hostName) ((Eval 'location.hostname') -eq $hostName) (Eval 'location.href')}
 # A policy that forbids inline styles refuses the injected style elements; the constructed stylesheet still hides.
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://native.localhost:$port/strict"});Start-Sleep -Seconds 3
 Check 'strict policy refuses inline styles' (Eval "document.getElementById('raijin-native-cosmetic').sheet===null") 'precondition'
 foreach($class in @('specific','ad-banner-300x250','ad.addon','card')){Check ('hidden under a strict policy '+$class) ((Eval "getComputedStyle(document.querySelector('.$class')).display") -eq 'none') $class}
 Go native.localhost
 foreach($class in @('specific','ad-banner-300x250','ad.addon','card')){Check ('hidden '+$class) ((Eval "getComputedStyle(document.querySelector('.$class')).display") -eq 'none') $class}
 Check 'document-created fetch' ((Eval 'earlyFetch') -eq '') (Eval 'earlyFetch')
 Check 'xhr action' ((Eval "new Promise(resolve=>{const x=new XMLHttpRequest();x.open('GET','/blocked-xhr');x.onload=()=>resolve(x.responseText);x.send();})") -eq '') 'empty response'
 Check 'same-origin frame cosmetics' ((Eval "getComputedStyle(frame.contentDocument.querySelector('.specific')).display") -eq 'none') 'frame'
 Check 'same-origin frame generic' ((Eval "getComputedStyle(frame.contentDocument.querySelector('.ad-banner-300x250')).display") -eq 'none') 'frame'
 [void](Eval "document.body.insertAdjacentHTML('beforeend','<div id=dynamic class=ad-banner-300x250>dynamic</div>')");Start-Sleep -Milliseconds 150
 Check 'dynamic generic' ((Eval 'getComputedStyle(dynamic).display') -eq 'none') 'dynamic'
 [void](Eval "history.pushState({},'', '/spa');document.body.insertAdjacentHTML('beforeend','<div id=spa class=ad-banner-300x250>spa</div>')");Start-Sleep -Milliseconds 300
 Check 'SPA keeps the hider running' (Eval "location.pathname==='/spa'&&window['raijin-generic-native'].stopped===false") 'address changed, same document'
 Check 'SPA cosmetic lifetime' (Eval "window['raijin-generic-native'].stats().documentMatches&&getComputedStyle(spa).display==='none'") 'new URL policy'
 [void](Eval "{const f=frame.contentDocument.createElement('iframe');f.id='nested';f.src='/frame';frame.contentDocument.body.appendChild(f)}");Start-Sleep -Seconds 2
 Check 'nested frame cosmetics' ((Eval "getComputedStyle(frame.contentDocument.getElementById('nested').contentDocument.querySelector('.specific')).display") -eq 'none') 'nested frame'
 [void](Eval "for(let i=0;i<5;i++){const f=document.createElement('iframe');f.src='/frame';document.body.appendChild(f)}");Start-Sleep -Seconds 3
 Check 'four-frame cosmetics bound' ((Eval "[...document.querySelectorAll('iframe'),frame.contentDocument.getElementById('nested')].filter(f=>f.contentDocument.getElementById('raijin-native-cosmetic')).length") -eq 4) 'four tracked frames'
 [void](Eval "frame.remove();{const f=document.createElement('iframe');f.id='replacement';f.src='/frame';document.body.appendChild(f)}");Start-Sleep -Seconds 2
 Check 'destroyed frame releases slot' ((Eval "getComputedStyle(replacement.contentDocument.querySelector('.specific')).display") -eq 'none') 'replacement frame'
 Go except.native.localhost
 Check 'generic exception' ((Eval "getComputedStyle(document.querySelector('.ad-banner-300x250')).display") -ne 'none') 'visible'
 Check 'scriptlet exception' ((Eval 'earlyFetch') -eq 'NETWORK') (Eval 'earlyFetch')
 Go skip.native.localhost
 Check 'generichide exception' ((Eval "getComputedStyle(document.querySelector('.ad-banner-300x250')).display") -ne 'none') 'visible'
 # Serve an owned HTTPS fixture through DevTools interception: YouTube's HSTS upgrades
 # loopback HTTP. Do not disable certificate checks or contact a live player.
 [void](Cdp $socket ([ref]$id) Fetch.enable @{patterns=@(@{urlPattern='https://www.youtube.com/*';resourceType='Document';requestStage='Request'})})
 $nav=[Text.Encoding]::UTF8.GetBytes('{"id":9000,"method":"Page.navigate","params":{"url":"https://www.youtube.com/native-fixture"}}')
 [void]$socket.SendAsync([ArraySegment[byte]]$nav,[Net.WebSockets.WebSocketMessageType]::Text,$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $paused=$null;$limit=[Threading.CancellationTokenSource]::new(10000)
 while(!$paused){$buffer=New-Object byte[] 65536;$received=$socket.ReceiveAsync([ArraySegment[byte]]$buffer,$limit.Token).GetAwaiter().GetResult();$packet=[Text.Encoding]::UTF8.GetString($buffer,0,$received.Count)|ConvertFrom-Json;if($packet.method -eq 'Fetch.requestPaused'){$paused=$packet.params.requestId}}
 $html="<!doctype html><title>YouTube owned fixture</title><script>window.ytInitialPlayerResponse={adPlacements:[1],playerAds:[2],videoDetails:{title:'kept'}};window.parsed=JSON.parse('{`"adSlots`": [1],`"ok`":true}');</script>"
 [void](Cdp $socket ([ref]$id) Fetch.fulfillRequest @{requestId=$paused;responseCode=200;responseHeaders=@(@{name='Content-Type';value='text/html'});body=[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($html))})
 Start-Sleep -Seconds 2
 [void](Cdp $socket ([ref]$id) Fetch.disable)
 Check 'loaded YouTube owned HTTPS fixture' ((Eval 'location.hostname') -eq 'www.youtube.com') (Eval 'location.href')
 Check 'YouTube early player guard' (Eval "!('adPlacements' in ytInitialPlayerResponse)&&!('playerAds' in ytInitialPlayerResponse)&&ytInitialPlayerResponse.videoDetails.title==='kept'") 'player data'
 Check 'YouTube JSON guard' (Eval "!('adSlots' in parsed)&&parsed.ok") 'JSON.parse'
 Go native.localhost
 Check 'navigation restores guard' ((Eval 'earlyFetch') -eq '') (Eval 'earlyFetch')
 if($BusyIframeCheck){
  # A cross-site frame runs posted-message tasks, rather than budget-throttled
  # timers. Site isolation is forced only for this owned functional fixture.
  [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://native.localhost:$port/busy-parent"});Start-Sleep -Seconds 4
  $watch=[Diagnostics.Stopwatch]::StartNew();$before=Get-TreeStats $p.Id;$at=$watch.Elapsed.TotalSeconds
  Start-Sleep -Seconds 10;$busy=Get-TreeStats $p.Id
  $busyPercent=($busy.cpuSeconds-$before.cpuSeconds)/($watch.Elapsed.TotalSeconds-$at)*100
  Check 'cross-site iframe is CPU busy before hiding' ($busyPercent -gt 40) ([math]::Round($busyPercent,1))
  # Match the resource harness: no attached DevTools client while testing sleep.
  $socket.Dispose();$socket=$null
  Add-Content -LiteralPath (Join-Path $root profile/open.txt) "http://native.localhost:$port/quiet"
  Start-Sleep -Seconds 60
  $before=Get-TreeStats $p.Id;$at=$watch.Elapsed.TotalSeconds
  Start-Sleep -Seconds 10;$after=Get-TreeStats $p.Id
  $quietPercent=($after.cpuSeconds-$before.cpuSeconds)/($watch.Elapsed.TotalSeconds-$at)*100
  Check 'hidden busy iframe is quiet after native guard' ($quietPercent -lt 15) ([math]::Round($quietPercent,1))
 }
}finally{
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$null
 if($socket){$socket.Dispose()}
 if($p){if($NoWindowUi){Stop-NativeFixture $p (Join-Path $root profile)}else{[void]$p.CloseMainWindow()};if(!$p.WaitForExit(10000)){foreach($child in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 Stop-Job $server;Remove-Job $server
 @{schema=1;noWindowUi=[bool]$NoWindowUi;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;checks=@($checks.ToArray());ownedDisposableFixture=$true;forcedSiteIsolationForBusyIframe=[bool]$BusyIframeCheck}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
