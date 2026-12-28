[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Raijin identifies to websites exactly as Microsoft Edge on the same engine (identity.rs; owner, 2026-12-10: Google refused sign-in as an
# embedded browser). On an owned profile and a loopback server: Raijin's own navigations (the test command file) and the page's script see Edge's
# brand list (Chromium, the GREASE brand, Microsoft Edge: no "Microsoft Edge WebView2") and no host bridge (window.chrome.webview). The first
# launch learns the engine's values (its first page may still carry the engine brand); a second launch applies them from the first request.
$ErrorActionPreference='Stop'
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-identity-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$srv=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok -and -not $script:failure){$script:failure="Failed: $name ($value)"}}
$port=Get-Random -Minimum 41000 -Maximum 42000;$debug=$port+1000
function Cmd($text){$f=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 60 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw 'Fixture command timeout'};Start-Sleep -Milliseconds 300}
# A loopback server that records each request's path and Sec-CH-UA header and asks for the full version list (as Google's sign-in pages do).
$server=[Net.HttpListener]::new();$server.Prefixes.Add("http://localhost:$port/");$server.Prefixes.Add("http://127.0.0.1:$port/");$server.Start()
$log=[Collections.Concurrent.ConcurrentQueue[string]]::new()
$srv=[PowerShell]::Create();[void]$srv.AddScript({param($s,$q)while($s.IsListening){try{$c=$s.GetContext();$q.Enqueue($c.Request.Url.AbsolutePath+'|'+$c.Request.Headers['sec-ch-ua']+'|'+$c.Request.Headers['sec-ch-ua-full-version-list']+'|'+[Uri]::UnescapeDataString($c.Request.Url.Query.TrimStart('?')));$u=$c.Request.Url.AbsolutePath;$h=if($u -eq '/withframe'){'<iframe src="http://127.0.0.1:'+$c.Request.Url.Port+'/frame"></iframe>'}elseif($u -eq '/with-google-frame'){'<iframe src="https://accounts.google.com/gsi/button?type=standard"></iframe>'}elseif($u -eq '/frame'){'<script>fetch("/frame-fetch?"+encodeURIComponent(JSON.stringify(navigator.userAgentData.brands.map(b=>b.brand))))</script>'}else{'ok'};$b=[Text.Encoding]::UTF8.GetBytes('<title>identity</title>'+$h);$c.Response.AddHeader('Accept-CH','Sec-CH-UA-Full-Version-List');$c.Response.ContentType='text/html';$c.Response.OutputStream.Write($b,0,$b.Length);$c.Response.Close()}catch{}}}).AddArgument($server).AddArgument($log);$handle=$srv.BeginInvoke()
function Requests($path){@($log.ToArray()|?{$_ -like "$path|*"})}
function Launch{
 $old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"
 try{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru}finally{$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old}
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 200};Start-Sleep 2
}
function PageScript($path,$target='page'){
 $page=$null;for($i=0;$i -lt 40 -and -not $page;$i++){try{$page=@((Invoke-RestMethod "http://127.0.0.1:$debug/json")|?{$_.type -eq $target -and $_.url -like "*$path"})[0]}catch{};if(-not $page){Start-Sleep -Milliseconds 250}}
 if(-not $page){return ''}
 $ws=[Net.WebSockets.ClientWebSocket]::new();[void]$ws.ConnectAsync([Uri]$page.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 try{$msg=@{id=1;method='Runtime.evaluate';params=@{expression="navigator.userAgentData.getHighEntropyValues(['fullVersionList']).then(h=>JSON.stringify(navigator.userAgentData.brands.map(b=>b.brand))+' '+JSON.stringify(h.fullVersionList.map(b=>b.brand))+' webview='+!!(window.chrome&&window.chrome.webview))";awaitPromise=$true;returnByValue=$true}}|ConvertTo-Json -Depth 5 -Compress
  $b=[Text.Encoding]::UTF8.GetBytes($msg);[void]$ws.SendAsync([ArraySegment[byte]]::new($b),'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
  $buf=New-Object byte[] 65536;$r=$ws.ReceiveAsync([ArraySegment[byte]]::new($buf),[Threading.CancellationToken]::None).GetAwaiter().GetResult();([Text.Encoding]::UTF8.GetString($buf,0,$r.Count)|ConvertFrom-Json).result.result.value}finally{$ws.Dispose()}
}
# The brand order and GREASE brand change with the engine's major version (Chromium's ShuffleBrandList, mirrored by identity.rs), so derive both from the installed runtime.
$pv=$null;foreach($k in 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}','HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'){if(!$pv){$pv=(Get-ItemProperty $k -ErrorAction SilentlyContinue).pv}}
$major=[int]($pv -split '\.')[0]
$chars=' ','(',':','-','.','/',')',';','=','?','_';$names=[string[]]::new(3);$order=@(@(0,1,2),@(0,2,1),@(1,0,2),@(1,2,0),@(2,0,1),@(2,1,0))[$major % 6]
$names[$order[0]]='Not'+$chars[$major % 11]+'A'+$chars[($major+1) % 11]+'Brand';$names[$order[1]]='Chromium';$names[$order[2]]='Microsoft Edge'
$edge='["'+($names -join '","')+'"]'
$header=($names|%{'"'+[regex]::Escape($_)+'";v="\d+"'}) -join ', '
$fullHeader=($names|%{'"'+[regex]::Escape($_)+'";v="[\d.]+"'}) -join ', '
try{
 Launch
 Cmd "navigate-active:http://localhost:$port/first";Start-Sleep 3
 $s=PageScript '/first'
 Check 'first launch: the first page''s script already sees Edge''s brand list and no host bridge' ($s -eq "$edge $edge webview=false") $s
 Cmd "navigate-active:http://127.0.0.1:$port/second";Start-Sleep 3
 $r=Requests '/second'|Select-Object -First 1
 Check 'first launch: later requests send Edge''s brand list, in Edge''s order, without the engine brand' ($r -match "^/second\|$header\|" -and $r -notmatch 'WebView2') $r
 Check 'the engine''s values were saved for the next launch' (Test-Path (Join-Path $data engine-identity-v2.txt)) ''
 Stop-Process -Id $p.Id -Force;Start-Sleep 2
 Launch
 Cmd "navigate-active:http://localhost:$port/again";Start-Sleep 3
 $r=Requests '/again'|Select-Object -First 1
 Check 'second launch: the very first request already sends Edge''s brand list' ($r -match "^/again\|$header\|" -and $r -notmatch 'WebView2') $r
 Check 'second launch: the full version list is Edge''s too' (($r -split '\|')[2] -match "^$fullHeader`$") $r
 $s=PageScript '/again'
 Check 'second launch: the page''s script sees Edge''s brand list and no host bridge' ($s -eq "$edge $edge webview=false") $s
 Cmd "navigate-active:http://localhost:$port/withframe";Start-Sleep 3
 $r=Requests '/frame-fetch'|Select-Object -First 1
 Check 'a frame from another site (its own engine process) sends and sees Edge''s brand list too' ($r -match "^/frame-fetch\|$header\|" -and ($r -split '\|')[3] -eq $edge) $r
 Cmd "navigate-active:http://localhost:$port/with-google-frame"
 $googleFrame=PageScript 'accounts.google.com/gsi/button*' 'iframe'
 Check 'an embedded Google sign-in frame keeps the Google Chrome identity' ($googleFrame -like '*"Google Chrome"*' -and $googleFrame -notlike '*Microsoft Edge*') $googleFrame
 Cmd "navigate-active:https://accounts.google.com/";Start-Sleep 5
 $s=PageScript 'accounts.google.com/*'
 Check 'Google''s own sites keep the engine''s own identity there, as Edge does (Google Chrome)' ($s -like '*"Google Chrome"*' -and $s -notlike '*Microsoft Edge*' -and $s -like '*webview=false') $s
 Cmd "navigate-active:http://localhost:$port/after-google";Start-Sleep 3
 $r=Requests '/after-google'|Select-Object -First 1
 Check 'the first request after leaving Google sends Edge''s brand list again' ($r -match "^/after-google\|$header\|" -and $r -notmatch 'WebView2') $r
 Cmd 'navigate-active:https://accounts.google.com/'
 [void](PageScript 'accounts.google.com/*')
 Cmd 'state';$beforeOwn=Get-Content (Join-Path $data native-identity-state.txt) -Raw
 Cmd "new-tab`nclose:0`nstate";$afterOwn=Get-Content (Join-Path $data native-identity-state.txt) -Raw
 Check 'closing the Google tab releases its tracked identity state' ($beforeOwn -match '(?m)^engineOwn=1\r?$' -and $afterOwn -match '(?m)^engineOwn=0\r?$') 'owned test snapshot counts'
 Cmd 'state';$state=Get-Content (Join-Path $data native-identity-state.txt) -Raw
 Check 'the identity override keeps the engine''s own user agent string' ($state -match '"userAgent":"Mozilla/5\.0 \(Windows NT 10\.0; Win64; x64\)[^"]* Edg/\d' -and $state -notmatch 'WebView2') ($state.Substring(0,[Math]::Min(200,$state.Length)))
}catch{$failure="$($_.Exception.Message)"}
finally{
 if($p -and !$p.HasExited){try{Stop-Process -Id $p.Id -Force}catch{}}
 try{$server.Stop();$server.Close()}catch{};try{$srv.Dispose()}catch{}
 [IO.File]::WriteAllText($Output,(@{suite='Identity';exe=$NativeExe;failure=$failure;checks=$checks}|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
 Start-Sleep 1;if(Test-Path $data){Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue}
}
"{0} pass / {1} fail {2}" -f @($checks|?{$_.success}).Count,@($checks|?{!$_.success}).Count,$failure
if($failure){exit 1}
