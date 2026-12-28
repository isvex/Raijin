[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# Blocker compatibility around a CAPTCHA challenge, at the request level, with the existing public lists (fault-injection build:
# RAIJIN_TEST_LISTS_BASE feeds them through the real maintenance worker). uBO filters carry
#   *$script,3p,denyallow=google.com|gstatic.com|recaptcha.net,domain=clik.pw
# The projection keeps the exclusion on the block via $to=~host. A separate fixture rule blocks a different
# script on gstatic, which must still be blocked even though the challenge script on that CDN loads.
# Only the two page documents (https://clik.pw/challenge and a control site) are answered by CDP Fetch; CDP Fetch would pre-empt Raijin's
# request filter, so the four scripts are NOT intercepted: their hosts resolve to a closed loopback port (--host-resolver-rules), so nothing
# leaves the machine. Per script request (CDP Network events): "blocked by Raijin" = Raijin's 307 to data: (Chromium reports it as
# ERR_UNSAFE_REDIRECT or as a redirect with status text "Blocked by Raijin"), Raijin's stand-in response (header X-Raijin-Stub: 1, for
# rules with a redirect resource) or a request cancelled before the network (ERR_BLOCKED_BY_CLIENT). In InPrivate the analytics request is
# cancelled by WebView2's own tracking prevention, which Raijin sets to Strict for private windows (profiles.rs), before Raijin's filter sees it
# (Test-NativeShellBlockAccounting.ps1 proves the attribution); Normal uses Balanced, so Raijin answers it with a stand-in. Both are blocks.
# Raijin's per-tab counter is recorded for reference; its accounting is checked by Test-NativeShellBlockAccounting.ps1.
# "Passed by Raijin" = the request reached the network stack and failed there (connection refused).
# Proves, at the request level only: on clik.pw Raijin passes the reCAPTCHA api.js and gstatic script and blocks the analytics tracker and a
# non-allowed third-party widget on the same page; on the control site the widget passes. It does NOT run the challenge scripts and does
# NOT show that a live CAPTCHA can be completed.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-captcha-compat-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$independentBlock='||www.gstatic.com/raijin-fixture-analytics.js$script'
Add-Content -LiteralPath (Join-Path $lists 'ubo-filters.txt') -Value $independentBlock -Encoding utf8
foreach($id in 'urlhaus','ubo-quickfixes'){if(!(Test-Path (Join-Path $lists "$id.txt"))){[IO.File]::WriteAllText((Join-Path $lists "$id.txt"),((1..700|ForEach-Object{"||$id-pad-$_.example"+'^'}) -join "`n"),[Text.UTF8Encoding]::new($false))}}
$listServer=Start-Job -ArgumentList $listPort,$lists -ScriptBlock{param($port,$dir)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($x=$r.ReadLine()){}
   $id=($line -split ' ')[1].Trim('/');$f=Join-Path $dir "$id.txt"
   if(Test-Path $f){$b=[IO.File]::ReadAllBytes($f);$st='200 OK'}else{$b=[byte[]]@();$st='404 Not Found'}
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $st`r`nContent-Type: text/plain`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);if($b.Length){$s.Write($b,0,$b.Length)}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$res=[ordered]@{captcha='https://www.google.com/recaptcha/api.js';gstatic='https://www.gstatic.com/recaptcha/releases/fixture/recaptcha__en.js';tracker='https://www.google-analytics.com/analytics.js';cdnTracker='https://www.gstatic.com/raijin-fixture-analytics.js';widget='https://cdn.unrelated-widget.example/widget.js'}
$pageHtml='<!doctype html><title>captcha-compat</title><h1>challenge</h1>'+(($res.Values|ForEach-Object{"<script src='$_'></script>"}) -join '')+"<script>window.__loaded=true</script>"
$checks=[Collections.Generic.List[object]]::new();$p=$null;$ws=$null;$failure=$null;$par=$null;$events=[Collections.Generic.List[object]]::new();$urls=@{}
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$oldBase=$env:RAIJIN_TEST_LISTS_BASE
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
# A small CDP pump: Fetch.requestPaused is answered from the fixture; everything else is recorded.
$script:cid=0;$script:recv=$null;$buf=New-Object byte[] 1048576;$script:acc=New-Object IO.MemoryStream
function Send($method,$params=@{}){$script:cid++;$b=[Text.Encoding]::UTF8.GetBytes((@{id=$script:cid;method=$method;params=$params}|ConvertTo-Json -Depth 8 -Compress));[void]$ws.SendAsync([ArraySegment[byte]]$b,'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:cid}
function Body($url){@('text/html',$pageHtml)}
function Pump([int]$ms,$waitId=$null){$until=[DateTime]::UtcNow.AddMilliseconds($ms)
 while([DateTime]::UtcNow -lt $until){
  if(!$script:recv){$script:recv=$ws.ReceiveAsync([ArraySegment[byte]]$buf,[Threading.CancellationToken]::None)}
  if(!$script:recv.Wait(100)){continue};$r=$script:recv.Result;$script:recv=$null;$script:acc.Write($buf,0,$r.Count);if(!$r.EndOfMessage){continue}
  $m=[Text.Encoding]::UTF8.GetString($script:acc.ToArray())|ConvertFrom-Json;$script:acc.SetLength(0)
  if($m.method -eq 'Fetch.requestPaused'){$u=$m.params.request.url;$events.Add([pscustomobject]@{kind='reached';url=$u});$t=Body $u
   [void](Send Fetch.fulfillRequest @{requestId=$m.params.requestId;responseCode=200;responseHeaders=@(@{name='Content-Type';value=$t[0]},@{name='Cache-Control';value='no-store'});body=[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($t[1]))})}
  elseif($m.method -eq 'Network.requestWillBeSent'){if($m.params.redirectResponse){$events.Add([pscustomobject]@{kind='redirected';url=$m.params.redirectResponse.url;status=$m.params.redirectResponse.status;statusText=$m.params.redirectResponse.statusText;to=$m.params.request.url})}else{$urls[$m.params.requestId]=$m.params.request.url}}
  elseif($m.method -eq 'Network.loadingFailed'){$events.Add([pscustomobject]@{kind='failed';url=$urls[$m.params.requestId];error=$m.params.errorText})}
  elseif($m.method -eq 'Network.responseReceived'){$h=$m.params.response.headers;$stub=$h.PSObject.Properties|Where-Object{$_.Name -ieq 'X-Raijin-Stub'}|Select-Object -First 1;$events.Add([pscustomobject]@{kind='response';url=$m.params.response.url;status=$m.params.response.status;stub=[bool]$stub})}
  elseif($waitId -and $m.id -eq $waitId){return $m}
 }}
function Eval($js){$i=Send Runtime.evaluate @{expression=$js;returnByValue=$true};$m=Pump 10000 $i;$m.result.result.value}
try{
 $env:RAIJIN_TEST_LISTS_BASE="http://127.0.0.1:$listPort"
 $par=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$root+'"'),'--test-open-file') -PassThru;Start-Sleep -Seconds 12
 $cache=Join-Path $root 'NativeFilters\public-rules.json'
 if(Test-Path $cache){$x=[IO.File]::ReadAllText($cache);$x=[regex]::Replace($x,'"CheckedUtc":"[^"]+"','"CheckedUtc":"'+[DateTime]::UtcNow.AddHours(-8).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00"');[IO.File]::WriteAllText($cache,$x,[Text.UTF8Encoding]::new($false))}
 Remove-Item (Join-Path $root 'NativeFilters\public-update-attempt.json') -ErrorAction Ignore
 $w=Start-Process $NativeExe -ArgumentList @('--maintenance','--normal-data-dir',('"'+$root+'"'),'--parent',"$($par.Id)",'--parent-start',"$($par.StartTime.ToFileTimeUtc())",'--test-open-file') -PassThru -WindowStyle Hidden;[void]$w.WaitForExit(180000)
 Check 'maintenance worker finished with the loopback lists' ($w.ExitCode -eq 0) "exit=$($w.ExitCode)"
 Stop-Process -Id $par.Id -Force -ErrorAction SilentlyContinue;Start-Sleep -Seconds 2
 $json=Get-Content $cache -Raw|ConvertFrom-Json;$text=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($json.Rules))
 Check 'the ingested rules scope the destination exclusions to the clik.pw rule' ($text.Contains('*$script,3p,domain=clik.pw,to=~google.com|~gstatic.com|~recaptcha.net') -and -not $text.Contains('@@||gstatic.com^$script,3p,domain=clik.pw') -and $text.Contains($independentBlock) -and $text.Contains('.google-analytics.com/')) 'rules checked'
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase
 $closed=Free-Port;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server --host-resolver-rules=`"MAP www.google.com 127.0.0.1:$closed,MAP www.gstatic.com 127.0.0.1:$closed,MAP www.google-analytics.com 127.0.0.1:$closed,MAP cdn.unrelated-widget.example 127.0.0.1:$closed,MAP clik.pw 127.0.0.1:$closed,MAP control-site.example 127.0.0.1:$closed`""
 $mode=if($InPrivate){@('--inprivate')}else{@()}
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null;for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $ws=[Net.WebSockets.ClientWebSocket]::new();[void]$ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 [void](Pump 500 (Send Network.enable));[void](Pump 2000 (Send Fetch.enable @{patterns=@(@{urlPattern='https://clik.pw/*';resourceType='Document';requestStage='Request'},@{urlPattern='https://control-site.example/*';resourceType='Document';requestStage='Request'})}))
 $result=[ordered]@{}
 foreach($site in 'https://clik.pw/challenge','https://control-site.example/challenge'){
  $events.Clear();[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),"navigate-active:$site");[void](Pump 6000)
  $flags=Eval 'JSON.stringify({loaded:!!window.__loaded,href:location.href})'|ConvertFrom-Json
  $one=[ordered]@{flags=$flags;events=@($events.ToArray())}
  foreach($k in $res.Keys){$u=$res[$k];$fail=@($events|Where-Object{$_.kind -eq 'failed' -and $_.url -eq $u}|ForEach-Object{$_.error});$stand=@($events|Where-Object{$_.kind -eq 'response' -and $_.url -eq $u -and $_.stub}).Count -gt 0;$redir=@($events|Where-Object{$_.kind -eq 'redirected' -and $_.url -eq $u -and $_.statusText -eq 'Blocked by Raijin'}).Count -gt 0
   $one[$k]=[ordered]@{blockedByRaijin=($stand -or $redir -or @($fail|Where-Object{$_ -match 'UNSAFE_REDIRECT|BLOCKED_BY_CLIENT'}).Count -gt 0);standIn=$stand;passedToNetwork=@($fail|Where-Object{$_ -match 'CONNECTION_REFUSED|CONNECTION_FAILED|ADDRESS_UNREACHABLE'}).Count -gt 0;errors=($fail -join ',')}}
  [IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),'state');Start-Sleep -Milliseconds 800
  $line=@(Get-Content (Join-Path $root native-state.txt)|Where-Object{$_ -like 'tab=*' -and $_ -match 'active=true'})|Select-Object -First 1
  $one['raijinBlockedCount']=if($line -match ';blocked=(\d+);'){[int]$Matches[1]}else{-1}
  $result[$site]=$one
 }
 $c=$result['https://clik.pw/challenge'];$o=$result['https://control-site.example/challenge']
 Check 'the fixture page itself loaded on clik.pw (served by Fetch)' ($c.flags.loaded -and $c.flags.href -eq 'https://clik.pw/challenge') ($c.flags|ConvertTo-Json -Compress)
 Check 'clik.pw: Raijin passes the reCAPTCHA api.js request to the network' ($c.captcha.passedToNetwork -and -not $c.captcha.blockedByRaijin) ($c.captcha|ConvertTo-Json -Compress)
 Check 'clik.pw: Raijin passes the gstatic reCAPTCHA script request to the network' ($c.gstatic.passedToNetwork -and -not $c.gstatic.blockedByRaijin) ($c.gstatic|ConvertTo-Json -Compress)
 Check 'clik.pw: Raijin blocks the analytics tracker on the same page (never reaches the network)' ($c.tracker.blockedByRaijin -and -not $c.tracker.passedToNetwork) ($c.tracker|ConvertTo-Json -Compress)
 Check 'clik.pw: the independent block still applies to the analytics script on the allowed challenge CDN' ($c.cdnTracker.blockedByRaijin -and -not $c.cdnTracker.passedToNetwork) ($c.cdnTracker|ConvertTo-Json -Compress)
 Check 'clik.pw: Raijin blocks an unrelated third-party script by the site rule' ($c.widget.blockedByRaijin -and -not $c.widget.passedToNetwork) ($c.widget|ConvertTo-Json -Compress)
 Check 'control site: the widget passes (the block came from the clik.pw rule), the tracker stays blocked, the challenge script passes' ($o.widget.passedToNetwork -and -not $o.widget.blockedByRaijin -and $o.tracker.blockedByRaijin -and $o.captcha.passedToNetwork) ("widget=$($o.widget|ConvertTo-Json -Compress) tracker=$($o.tracker|ConvertTo-Json -Compress)")
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 if($ws){$ws.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-NativeFixture $proc $root;[void]$proc.WaitForExit(10000)}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $listServer;Remove-Job $listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();results=$result;
   proves='Request level only: on clik.pw Raijin''s request filter passes the reCAPTCHA api.js and gstatic script requests to the network stack (which then fails on a closed loopback port) and blocks the analytics tracker and a non-allowed third-party script on the same page; on a control site the widget passes. The challenge scripts are not run; this does not show that a live CAPTCHA can be completed.'}|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
