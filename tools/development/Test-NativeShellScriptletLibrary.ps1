[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate,[switch]$RecordAll)
# uBlock Origin's scriptlet library: list scriptlets the native parser does not implement run from the bundled uBO functions with the list's DATA arguments, on the hosts that name them.
# Checks: a library scriptlet from a list runs (also on a page with a strict CSP), an exception cancels it, a trusted scriptlet runs from a uBO list and is ignored from another list.
# Needs a fault-injection build (RAIJIN_TEST_LISTS_BASE feeds loopback lists through the real maintenance worker); the fixture is 127.0.0.1.
$ErrorActionPreference='Stop'
# Windows PowerShell started from PowerShell 7 inherits its module path and then cannot load its own Utility module.
if($PSVersionTable.PSEdition -ne 'Core'){$env:PSModulePath=Join-Path $PSHOME Modules;Import-Module Microsoft.PowerShell.Utility}
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$nativeSha256=(Get-FileHash -LiteralPath $NativeExe).Hash
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-scriptlet-library-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

127.0.0.1##+js(set-attr, #target, data-lib, true)
/sw-blocked-probe^
127.0.0.1##+js(set-attr, #other, data-lib, true)
127.0.0.1#@#+js(set-attr, #other, data-lib, true)
127.0.0.1##+js(trusted-replace-argument, Math.floor, 0, 7)
127.0.0.1##+js(set-constant, ltTestFlag, true)
127.0.0.1>>##+js(set-attr, #target, data-anc, true)
nomatch.example>>##+js(set-attr, #target, data-no, true)
127.0.0.1##+js(json-prune-fetch-response, fetchAdvert, , propsToMatch, /fetch-target)
127.0.0.1##+js(json-prune-fetch-response, excepted, , propsToMatch, /fetch-target)
127.0.0.1#@#+js(json-prune-fetch-response, excepted, , propsToMatch, /fetch-target)
127.0.0.1##+js(json-prune-xhr-response, xhrAdvert, , propsToMatch, /xhr-target)
127.0.0.1##+js(json-prune-fetch-response, postAdvert, , propsToMatch, url:/json-method method:/^POST$/)
127.0.0.1##+js(json-prune-fetch-response, getAdvert, , propsToMatch, url:/json-method method:/^GET$/)
127.0.0.1##+js(json-prune-xhr-response, absentAdvert, , propsToMatch, url:/json-method referrer:/does-not-apply/)
127.0.0.1##+js(json-prune-xhr-response, postAdvert, , propsToMatch, url:/json-method method:/^POST$/)
'@
$untrusted=@'

127.0.0.1##+js(trusted-replace-argument, Math.ceil, 0, 9)
'@
Add-Content -LiteralPath (Join-Path $lists 'easylist.txt') -Value $untrusted -Encoding utf8
Add-Content -LiteralPath (Join-Path $lists 'ubo-filters.txt') -Value $rules -Encoding utf8
foreach($id in 'urlhaus','ubo-quickfixes'){if(!(Test-Path (Join-Path $lists "$id.txt"))){[IO.File]::WriteAllText((Join-Path $lists "$id.txt"),((1..700|ForEach-Object{"||$id-pad-$_.example"+'^'}) -join "`n"),[Text.UTF8Encoding]::new($false))}}
$listServer=Start-Job -ArgumentList $listPort,$lists -ScriptBlock{param($port,$dir)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($x=$r.ReadLine()){}
   $id=($line -split ' ')[1].Trim('/');$f=Join-Path $dir "$id.txt"
   if(Test-Path $f){$b=[IO.File]::ReadAllBytes($f);$st='200 OK'}else{$b=[byte[]]@();$st='404 Not Found'}
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $st`r`nContent-Type: text/plain`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);if($b.Length){$s.Write($b,0,$b.Length)}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$server=Start-Job -ArgumentList $port,$root -ScriptBlock{param($port,$root)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $root ready.txt),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   [IO.File]::AppendAllText((Join-Path $root requests.txt),($line+"`n"))
   $path=($line -split ' ')[1];$title=if($path -like '/dest*'){'Destination'}else{'Reached '+($path -split '\?')[0]}
   $html=if($path -like '/ftop2*'){"<!doctype html><title>top2</title><iframe src='http://localhost:$port/fin'></iframe>"}
    elseif($path -like '/ftop*'){"<!doctype html><title>top</title><iframe src='http://127.0.0.1:$port/fin'></iframe>"}
    elseif($path -like '/fin*'){"<!doctype html><title>frame</title><div id=target></div><script>setTimeout(function(){var t=document.getElementById('target');new Image().src='/beacon?lib='+t.getAttribute('data-lib')+'&anc='+t.getAttribute('data-anc')+'&no='+t.getAttribute('data-no')+'&flag='+window.ltTestFlag+'&h='+location.hostname},900)</script>"}
    else{"<!doctype html><title>$title</title><h1>$title</h1><div id=target></div><div id=other></div>"}
   $type='text/html; charset=utf-8'
   if($path -in '/fetch-target','/xhr-target','/json-benign'){
    $html='{"fetchAdvert":1,"xhrAdvert":1,"excepted":1,"content":1}'
    $type='application/json'
   }
   if($path -in '/json-method','/other-method'){
    $html='{"postAdvert":1,"getAdvert":1,"absentAdvert":1,"content":1}'
    $type='application/json'
   }
   if($path -eq '/sw.js'){
    $html="self.addEventListener('install',e=>self.skipWaiting());self.addEventListener('activate',e=>e.waitUntil(clients.claim().then(()=>Promise.allSettled([fetch('/sw-blocked-probe'),fetch('/sw-allowed-probe')]))));self.addEventListener('fetch',e=>e.respondWith(fetch(e.request)))"
    $type='application/javascript'
   }
   if($path -eq '/shared.js'){$html="onconnect=e=>Promise.allSettled([fetch('/sw-blocked-probe?shared'),fetch('/shared-allowed-probe')]).then(()=>e.ports[0].postMessage('ok'))";$type='application/javascript'}
   $body=[Text.Encoding]::UTF8.GetBytes($html)
   $csp=if($path -like '/csp*'){"Content-Security-Policy: script-src 'none'`r`n"}else{''}
   $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`n$($csp)Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$failure=$null;$par=$null
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$oldBase=$env:RAIJIN_TEST_LISTS_BASE
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok -and !$RecordAll){throw "Failed: $name ($value)"}}
function Log($name){$file=Join-Path $root $name;if(Test-Path $file){Get-Content $file -Raw}else{''}}
try{
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $root ready.txt));$i++){Start-Sleep -Milliseconds 250}
 $mode=if($InPrivate){@('--inprivate')}else{@()}
 $env:RAIJIN_TEST_LISTS_BASE="http://127.0.0.1:$listPort"
 $par=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$root+'"'),'--test-open-file') -PassThru;Start-Sleep -Seconds 12
 $cache=Join-Path $root 'NativeFilters\public-rules.json'
 if(Test-Path $cache){$x=[IO.File]::ReadAllText($cache);$x=[regex]::Replace($x,'"CheckedUtc":"[^"]+"','"CheckedUtc":"'+[DateTime]::UtcNow.AddHours(-8).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00"');[IO.File]::WriteAllText($cache,$x,[Text.UTF8Encoding]::new($false))}
 Remove-Item (Join-Path $root 'NativeFilters\public-update-attempt.json') -ErrorAction Ignore
 $w=Start-Process $NativeExe -ArgumentList @('--maintenance','--normal-data-dir',('"'+$root+'"'),'--parent',"$($par.Id)",'--parent-start',"$($par.StartTime.ToFileTimeUtc())",'--test-open-file') -PassThru -WindowStyle Hidden;[void]$w.WaitForExit(180000)
 Check 'maintenance worker finished with the loopback lists' ($w.ExitCode -eq 0) "exit=$($w.ExitCode)"
 Stop-Process -Id $par.Id -Force -ErrorAction SilentlyContinue;Start-Sleep -Seconds 2
 $json=Get-Content $cache -Raw|ConvertFrom-Json;$text=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($json.Rules))
 Check 'the ingested rules keep the library scriptlets, the trusted one only from the uBO list' ($text.Contains('127.0.0.1>>##+js(set-attr, #target, data-anc, true)') -and $text.Contains('127.0.0.1##+js(set-attr, #target, data-lib, true)') -and $text.Contains('trusted-replace-argument, Math.floor, 0, 7') -and -not $text.Contains('trusted-replace-argument, Math.ceil')) 'library rules present'
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){throw 'Fixture JavaScript failed.'};$r.result.result.value}
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 function Go($u){[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),"navigate-active:$u");Start-Sleep -Seconds 4}
 function Here{try{[pscustomobject]@{title=(Eval 'document.title');href=(Eval 'location.href')}}catch{[pscustomobject]@{title='ERR '+$_.Exception.Message;href=''}}}
 function Probe($js){try{Eval $js}catch{'ERR '+$_.Exception.Message}}
 Go "http://127.0.0.1:$port/lib";Start-Sleep -Seconds 2
 Check 'a library scriptlet (set-attr) runs on a listed host' ((Probe "document.getElementById('target').getAttribute('data-lib')") -eq 'true') (Probe "document.getElementById('target').outerHTML")
 Check 'a native (hand-written) scriptlet still runs beside the library ones' ((Probe 'String(window.ltTestFlag)') -eq 'true') (Probe 'String(window.ltTestFlag)')
 Check 'an exception cancels the library scriptlet it names' ((Probe "document.getElementById('other').getAttribute('data-lib')") -eq $null) (Probe "document.getElementById('other').outerHTML")
 Check 'a trusted library scriptlet runs from a uBO list' ((Probe 'Math.floor(1.2)') -eq 7) (Probe 'String(Math.floor(1.2))')
 Check 'the same trusted scriptlet from another list is ignored' ((Probe 'Math.ceil(1.2)') -eq 2) (Probe 'String(Math.ceil(1.2))')
 $probeJson=@'
void (async () => {
  const xhr = (path, request = new XMLHttpRequest(), readBeforeSend, method = 'GET') => new Promise((resolve, reject) => {
    request.open(method, path);
    request.responseType = 'json';
    request.onload = () => resolve(request.response);
    request.onerror = reject;
    if (readBeforeSend) readBeforeSend(request.response);
    request.send();
  });
  const get = path => fetch(path).then(response => response.json());
  const unmodified = value => value?.fetchAdvert === 1 && value.xhrAdvert === 1 && value.excepted === 1 && value.content === 1;
  const [fetchTarget, xhrTarget, fetchOther, xhrOther, fetchBenign, xhrBenign] = await Promise.all([
    get('/fetch-target'), xhr('/xhr-target'), get('/xhr-target'), xhr('/fetch-target'), get('/json-benign'), xhr('/json-benign')
  ]);
  let pendingWasNull = false;
  const afterPending = await xhr('/xhr-target', new XMLHttpRequest(), value => { pendingWasNull = value === null; });
  const reusable = new XMLHttpRequest();
  const first = await xhr('/xhr-target', reusable);
  const second = await xhr('/json-benign', reusable);
  let rejectedOpen = false;
  try { reusable.open('invalid method', '/xhr-target'); }
  catch (error) { rejectedOpen = error.name === 'SyntaxError'; }
  let decoyReads = 0;
  const decoyInit = Object.freeze({method: 'post', get url() { decoyReads++; return '/json-method'; }});
  const [implicitGet, explicitPost, requestPost, overrideGet, missingXhrProperty, xhrPost, decoy] = await Promise.all([
    get('/json-method'), fetch('/json-method', {method: 'POST'}).then(response => response.json()),
    get(new Request('/json-method', {method: 'POST'})),
    fetch(new Request('/json-method', {method: 'POST'}), {method: 'get'}).then(response => response.json()),
    xhr('/json-method'), xhr('/json-method', new XMLHttpRequest(), undefined, 'pOsT'),
    fetch('/other-method', decoyInit).then(response => response.json())
  ]);
  const onlyGet = value => value?.getAdvert === undefined && value?.postAdvert === 1 && value.content === 1;
  const onlyPost = value => value?.postAdvert === undefined && value?.getAdvert === 1 && value.content === 1;
  window.pruneResult = {
    fetch: fetchTarget != null && fetchTarget.fetchAdvert === undefined && fetchTarget.xhrAdvert === 1 && fetchTarget.excepted === 1 && fetchTarget.content === 1,
    xhr: xhrTarget != null && xhrTarget.xhrAdvert === undefined && xhrTarget.fetchAdvert === 1 && xhrTarget.excepted === 1 && xhrTarget.content === 1,
    controls: [fetchOther, xhrOther, fetchBenign, xhrBenign, JSON.parse('{"fetchAdvert":1,"xhrAdvert":1,"excepted":1,"content":1}')].every(unmodified),
    pending: pendingWasNull && afterPending != null && afterPending.xhrAdvert === undefined && afterPending.content === 1,
    reopened: first != null && first.xhrAdvert === undefined && unmodified(second),
    failedOpen: rejectedOpen && unmodified(reusable.response),
    requestMethods: onlyGet(implicitGet) && onlyPost(explicitPost) && onlyPost(requestPost) && onlyGet(overrideGet) && onlyPost(xhrPost),
    inputUrl: decoyReads === 0 && decoy?.postAdvert === 1 && decoy.getAdvert === 1 && decoy.content === 1,
    missingXhrProperty: missingXhrProperty?.absentAdvert === 1 && missingXhrProperty.content === 1
  };
})().catch(error => { window.pruneResult = { error: String(error) }; })
'@
 [void](Probe $probeJson)
 $prune=$null
 for($i=0;$i -lt 30 -and !$prune;$i++){Start-Sleep -Milliseconds 200;$prune=Probe 'window.pruneResult'}
 $details=$prune|ConvertTo-Json -Compress
 Check 'fetch JSON pruning preserves URL scope, exceptions and unrelated response fields' ($prune.fetch -eq $true) $details
 Check 'XHR JSON pruning preserves URL scope and unrelated response fields' ($prune.xhr -eq $true) $details
 Check 'JSON outside the requested transport or URL and ordinary parsing stay intact' ($prune.controls -eq $true) $details
 Check 'reading a pending XHR leaves its eventual pruned JSON available' ($prune.pending -eq $true) $details
 Check 'reusing an XHR for another URL resets the pruning scope' ($prune.reopened -eq $true) $details
 Check 'a failed XHR open preserves the last response and its scope' ($prune.failedOpen -eq $true) $details
 Check 'JSON pruning respects the Fetch default, Request override and normalized standard methods' ($prune.requestMethods -eq $true) $details
 Check 'fetch JSON pruning ignores a decoy URL supplied in RequestInit' ($prune.inputUrl -eq $true) $details
 Check 'an absent XHR predicate property leaves JSON intact' ($prune.missingXhrProperty -eq $true) $details
 Go "http://127.0.0.1:$port/csp";Start-Sleep -Seconds 2
 Check 'the library script also runs on a page with a strict content security policy' ((Probe "document.getElementById('target').getAttribute('data-lib')") -eq 'true') (Probe "document.getElementById('target').outerHTML")
 Go "http://localhost:$port/lib";Start-Sleep -Seconds 2
 Check 'a host that is not listed gets nothing' ((Probe "document.getElementById('target').getAttribute('data-lib')") -eq $null -and (Probe 'Math.floor(1.2)') -eq 1) (Probe 'String(Math.floor(1.2))')
 Go "http://localhost:$port/ftop";Start-Sleep -Seconds 3
 Check 'a frame of another origin gets the rules of its own host' ((Log requests.txt) -match 'GET /beacon\?lib=true&anc=true&no=null&flag=true&h=127.0.0.1') (Log requests.txt)
 Go "http://127.0.0.1:$port/ftop2";Start-Sleep -Seconds 3
 Check 'a host>> rule applies to a frame below that host, and one naming another host does not' ((Log requests.txt) -match 'GET /beacon\?lib=null&anc=true&no=null&flag=undefined&h=localhost') (Log requests.txt)
 Go "http://127.0.0.1:$port/lib";[void](Probe "window.swState='pending';navigator.serviceWorker.register('/sw.js').then(()=>navigator.serviceWorker.ready).then(()=>{window.swState='ready'},e=>{window.swState=String(e)});1");Start-Sleep -Seconds 4;$swState=Probe 'window.swState'
 Go "http://127.0.0.1:$port/lib?again";Start-Sleep -Seconds 2
 Check 'a page served through its own service worker still gets its scriptlet rules' ((Probe 'String(!!navigator.serviceWorker.controller)') -eq 'true' -and (Probe "document.getElementById('target').getAttribute('data-lib')") -eq 'true') ((Probe "String(!!navigator.serviceWorker.controller)+' '+document.getElementById('target').outerHTML")+" sw=$swState")
 Check 'a request made by the service worker itself is filtered too' ((Log requests.txt) -match 'GET /sw-allowed-probe' -and (Log requests.txt) -notmatch 'GET /sw-blocked-probe') (Log requests.txt)
 [void](Probe "window.sharedState='pending';new SharedWorker('/shared.js').port.onmessage=e=>{window.sharedState=e.data};1");Start-Sleep -Seconds 4
 Check 'a request made by a shared worker is filtered too' ((Log requests.txt) -match 'GET /shared-allowed-probe' -and (Log requests.txt) -notmatch 'sw-blocked-probe\?shared') ((Log requests.txt)+" shared="+(Probe 'window.sharedState'))
 Check 'the rules request never reaches the site' ((Log requests.txt) -notmatch '__raijin') (Log requests.txt)
 Check 'no check call failed' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=$nativeSha256;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
$failed=@($checks|Where-Object {!$_.success})
if($failed.Count){throw "Failed checks: $(($failed|ForEach-Object {$_.name}) -join '; ')"}
