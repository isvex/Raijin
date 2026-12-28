[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate,[switch]$StrictTracking,[int]$Repeats=3)
# Which layer handles a request, and the per-tab blocked counter, one request at a time (fault-injection build).
#  * Lists: the existing public lists through the real maintenance worker (RAIJIN_TEST_LISTS_BASE) plus one owned rule,
#    ||raijin-control-block.example^ (a host no tracker list knows): the Raijin-only blocked control.
#  * Documents are answered by CDP Fetch; subresources are NOT intercepted (CDP Fetch would pre-empt Raijin's filter). Every fixture host
#    resolves to a closed loopback port (--host-resolver-rules): nothing leaves the machine; a request that passes every layer fails with
#    connection refused.
#  * RAIJIN_TEST_REQUEST_TRACE=1 makes the fault-injection build log every request that reached Raijin's WebResourceRequested callback with
#    Raijin's outcome (request-trace.txt). "Raijin never saw it" = no trace line; "Raijin blocked it" = trace `blocked` (+ its request log).
#  * Each request is injected alone as <script src> on an empty page; the active tab's counter (native-state.txt `blocked=`) is read before
#    and after (and once more 1 s later, for late callbacks). Then: a second tab's activity must not change the first tab's count, and a
#    navigation resets it. Modes: Normal (WebView2 tracking prevention Balanced), -StrictTracking (Normal profile at Strict) and -InPrivate (Strict).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-block-accounting-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$listPort=Free-Port;$debug=Free-Port;$closed=Free-Port;$pagePort=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
Add-Content -LiteralPath (Join-Path $lists 'easylist.txt') -Value "`n||raijin-control-block.example^`n" -Encoding utf8
foreach($id in 'urlhaus','ubo-quickfixes'){if(!(Test-Path (Join-Path $lists "$id.txt"))){[IO.File]::WriteAllText((Join-Path $lists "$id.txt"),((1..700|ForEach-Object{"||$id-pad-$_.example"+'^'}) -join "`n"),[Text.UTF8Encoding]::new($false))}}
$listServer=Start-Job -ArgumentList $listPort,$lists -ScriptBlock{param($port,$dir)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($x=$r.ReadLine()){}
   $id=($line -split ' ')[1].Trim('/');$f=Join-Path $dir "$id.txt"
   if(Test-Path $f){$b=[IO.File]::ReadAllBytes($f);$st='200 OK'}else{$b=[byte[]]@();$st='404 Not Found'}
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $st`r`nContent-Type: text/plain`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);if($b.Length){$s.Write($b,0,$b.Length)}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
# The second tab's page comes from a plain loopback server (CDP Fetch is attached to the first tab only).
$otherHtml="<!doctype html><title>other</title><script src='https://www.google-analytics.com/analytics.js?tab=2'></script><script src='https://raijin-control-block.example/x.js?tab=2'></script>"
$pageServer=Start-Job -ArgumentList $pagePort,$otherHtml -ScriptBlock{param($port,$html)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$b=[Text.Encoding]::UTF8.GetBytes($html)
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($x=$r.ReadLine()){}
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$requests=[ordered]@{blockControl='https://raijin-control-block.example/x.js';allowControl='https://raijin-control-allow.example/ok.js';recaptcha='https://www.google.com/recaptcha/api.js';analytics='https://www.google-analytics.com/analytics.js'}
$hosts=@('www.google.com','www.gstatic.com','www.google-analytics.com','cdn.unrelated-widget.example','raijin-control-block.example','raijin-control-allow.example','control-site.example','other-tab.example','clik.pw')
$pages=@{'https://control-site.example/'='<!doctype html><title>empty</title><h1>empty</h1>'
 'https://clik.pw/'=('<!doctype html><title>clik</title>'+((@('https://www.google.com/recaptcha/api.js','https://www.gstatic.com/recaptcha/releases/fixture/recaptcha__en.js',$requests.analytics,'https://cdn.unrelated-widget.example/widget.js')|ForEach-Object{"<script src='$_'></script>"}) -join ''))}
$checks=[Collections.Generic.List[object]]::new();$rows=[Collections.Generic.List[object]]::new();$p=$null;$ws=$null;$failure=$null;$par=$null;$events=[Collections.Generic.List[object]]::new();$urls=@{};$extra=[ordered]@{}
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$oldBase=$env:RAIJIN_TEST_LISTS_BASE;$oldTrace=$env:RAIJIN_TEST_REQUEST_TRACE
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$script:cid=0;$script:recv=$null;$buf=New-Object byte[] 1048576;$script:acc=New-Object IO.MemoryStream
function Send($method,$params=@{}){$script:cid++;$b=[Text.Encoding]::UTF8.GetBytes((@{id=$script:cid;method=$method;params=$params}|ConvertTo-Json -Depth 8 -Compress));[void]$ws.SendAsync([ArraySegment[byte]]$b,'Text',$true,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:cid}
function Pump([int]$ms,$waitId=$null){$until=[DateTime]::UtcNow.AddMilliseconds($ms)
 while([DateTime]::UtcNow -lt $until){
  if(!$script:recv){$script:recv=$ws.ReceiveAsync([ArraySegment[byte]]$buf,[Threading.CancellationToken]::None)}
  if(!$script:recv.Wait(100)){continue};$r=$script:recv.Result;$script:recv=$null;$script:acc.Write($buf,0,$r.Count);if(!$r.EndOfMessage){continue}
  $m=[Text.Encoding]::UTF8.GetString($script:acc.ToArray())|ConvertFrom-Json;$script:acc.SetLength(0)
  if($m.method -eq 'Fetch.requestPaused'){$u=$m.params.request.url;$key=($pages.Keys|Where-Object{$u.StartsWith($_)}|Select-Object -First 1);$html=if($key){$pages[$key]}else{'<!doctype html><title>x</title>'}
   [void](Send Fetch.fulfillRequest @{requestId=$m.params.requestId;responseCode=200;responseHeaders=@(@{name='Content-Type';value='text/html'},@{name='Cache-Control';value='no-store'});body=[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($html))})}
  elseif($m.method -eq 'Network.requestWillBeSent'){if($m.params.redirectResponse){$events.Add([pscustomobject]@{kind='redirected';url=$m.params.redirectResponse.url;statusText=$m.params.redirectResponse.statusText})}else{$urls[$m.params.requestId]=$m.params.request.url}}
  elseif($m.method -eq 'Network.loadingFailed'){$events.Add([pscustomobject]@{kind='failed';url=$urls[$m.params.requestId];error=$m.params.errorText;blockedReason=$m.params.blockedReason})}
  elseif($m.method -eq 'Network.responseReceived'){$h=$m.params.response.headers;$stub=$h.PSObject.Properties|Where-Object{$_.Name -ieq 'X-Raijin-Stub'}|Select-Object -First 1;$events.Add([pscustomobject]@{kind='response';url=$m.params.response.url;status=$m.params.response.status;stub=[bool]$stub})}
  elseif($waitId -and $m.id -eq $waitId){return $m}
 }}
function Eval($js){$i=Send Runtime.evaluate @{expression=$js;returnByValue=$true};$m=Pump 10000 $i;$m.result.result.value}
function Cmd($t){[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),$t);for($i=0;$i -lt 100 -and (Test-Path (Join-Path $root "native-commands-$($p.Id).txt"));$i++){[void](Pump 20)}}
function Tabs{Cmd 'state';[void](Pump 400);@([IO.File]::ReadAllLines((Join-Path $root native-state.txt))|Where-Object{$_ -like 'tab=*'}|ForEach-Object{[pscustomobject]@{index=[int]([regex]::Match($_,'^tab=(\d+)').Groups[1].Value);blocked=[int]([regex]::Match($_,';blocked=(\d+);').Groups[1].Value);active=($_ -match ';active=true;');epoch=[int]([regex]::Match($_,';epoch=(\d+);').Groups[1].Value)}})}
function Count([int]$index=0){(Tabs|Where-Object{$_.index -eq $index}).blocked}
function Trace{$f=Join-Path $root request-trace.txt;if(Test-Path $f){@([IO.File]::ReadAllLines($f))}else{@()}} # plain strings (Get-Content adds provider properties that bloat the JSON)
function Classify($u){$e=@($events|Where-Object{$_.url -eq $u});$err=($e|Where-Object kind -eq 'failed'|ForEach-Object{$_.error}) -join ',';$why=($e|Where-Object kind -eq 'failed'|ForEach-Object{$_.blockedReason}|Where-Object{$_}) -join ','
 [pscustomobject]@{standIn=@($e|Where-Object{$_.kind -eq 'response' -and $_.stub}).Count -gt 0;errors=$err;blockedReason=$why;network=($err -match 'CONNECTION_REFUSED')}}
try{
 $env:RAIJIN_TEST_LISTS_BASE="http://127.0.0.1:$listPort"
 $par=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$root+'"'),'--test-open-file') -PassThru;Start-Sleep -Seconds 12
 $cache=Join-Path $root 'NativeFilters\public-rules.json'
 if(Test-Path $cache){$x=[IO.File]::ReadAllText($cache);$x=[regex]::Replace($x,'"CheckedUtc":"[^"]+"','"CheckedUtc":"'+[DateTime]::UtcNow.AddHours(-8).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00"');[IO.File]::WriteAllText($cache,$x,[Text.UTF8Encoding]::new($false))}
 Remove-Item (Join-Path $root 'NativeFilters\public-update-attempt.json') -ErrorAction Ignore
 $w=Start-Process $NativeExe -ArgumentList @('--maintenance','--normal-data-dir',('"'+$root+'"'),'--parent',"$($par.Id)",'--parent-start',"$($par.StartTime.ToFileTimeUtc())",'--test-open-file') -PassThru -WindowStyle Hidden;[void]$w.WaitForExit(180000)
 Check 'maintenance worker finished with the loopback lists' ($w.ExitCode -eq 0) "exit=$($w.ExitCode)"
 Stop-Process -Id $par.Id -Force -ErrorAction SilentlyContinue;Start-Sleep -Seconds 2
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase;$env:RAIJIN_TEST_REQUEST_TRACE='1'
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server --host-resolver-rules=`""+(($hosts|ForEach-Object{"MAP $_ 127.0.0.1:$closed"}) -join ',')+"`""
 $mode=@();if($InPrivate){$mode+='--inprivate'};if($StrictTracking){$mode+='--strict-tracking'}
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_REQUEST_TRACE=$oldTrace
 $target=$null;for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $ws=[Net.WebSockets.ClientWebSocket]::new();[void]$ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 [void](Pump 500 (Send Network.enable));[void](Pump 2000 (Send Fetch.enable @{patterns=@(@{urlPattern='https://*';resourceType='Document';requestStage='Request'})}))
 $prefs=try{[IO.File]::ReadAllText((Join-Path $root native-preferences-state.txt))}catch{''};$extra.preferences=$prefs
 # --- 1. One request at a time on an empty page
 Cmd 'navigate-active:https://control-site.example/';[void](Pump 3000)
 Check 'the empty page loaded' ((Eval 'location.href') -eq 'https://control-site.example/') (Eval 'location.href')
 for($rep=1;$rep -le $Repeats;$rep++){foreach($k in $requests.Keys){
  $u="$($requests[$k])?r=$rep";$events.Clear();$t0=(Trace).Count;$before=Count
  [void](Eval "(()=>{const s=document.createElement('script');s.src='$u';document.head.appendChild(s);return 1})()");[void](Pump 2500)
  $after=Count;[void](Pump 1000);$late=Count
  $seen=@(Trace|Select-Object -Skip $t0|Where-Object{$_.EndsWith("`t$u")});$c=Classify $u
  $rows.Add([pscustomobject]@{repeat=$rep;request=$k;url=$u;raijinSaw=$seen.Count;raijinOutcome=(($seen|ForEach-Object{($_ -split "`t")[1]}) -join ',');standIn=$c.standIn;errors=$c.errors;blockedReason=$c.blockedReason;reachedNetwork=$c.network;counterBefore=$before;counterAfter=$after;counterLate=$late})
 }}
 # --- 2. Another tab's activity leaves this tab's count alone; 3. a navigation resets it
 $a0=Count 0
 Add-Content (Join-Path $root open.txt) "http://127.0.0.1:$pagePort/other";[void](Pump 2500);$t=Tabs;$second=($t|Where-Object{$_.index -eq 1})
 if($second){Cmd 'select:1';[void](Pump 3500)};$t=Tabs;$extra.tabs=@($t)
 $extra.crossTab=[ordered]@{firstTabBefore=$a0;firstTabAfter=($t|Where-Object{$_.index -eq 0}).blocked;secondTab=($t|Where-Object{$_.index -eq 1}).blocked;secondTabTrace=@(Trace|Where-Object{$_ -match 'tab=2|/other'})}
 Cmd 'select:0';[void](Pump 1500);$e0=(Tabs|Where-Object{$_.index -eq 0}).epoch
 Cmd 'navigate-active:https://control-site.example/?reset';[void](Pump 3000);$t=Tabs;$extra.navigationReset=[ordered]@{before=$a0;after=($t|Where-Object{$_.index -eq 0}).blocked;epochBefore=$e0;epochAfter=($t|Where-Object{$_.index -eq 0}).epoch}
 # --- 4. The clik.pw page of the CAPTCHA fixture, to name every request Raijin counts there
 $t0=(Trace).Count;$events.Clear();Cmd 'navigate-active:https://clik.pw/';[void](Pump 4000)
 $extra.clik=[ordered]@{counter=Count;trace=@(Trace|Select-Object -Skip $t0);events=@($events.ToArray())}
 # --- Expectations: the counter counts what Raijin itself blocked or changed for the page, exactly once, and nothing else.
 foreach($r in $rows){$exp=if($r.raijinOutcome -eq 'blocked'){1}else{0};$r|Add-Member expectedDelta $exp;$r|Add-Member actualDelta ($r.counterAfter-$r.counterBefore)}
 Check 'the Raijin controls and the reCAPTCHA request reach Raijin''s callback every time' (@($rows|Where-Object{$_.request -ne 'analytics' -and $_.raijinSaw -ne 1}).Count -eq 0) (($rows|Where-Object{$_.request -ne 'analytics'}|ForEach-Object{"$($_.request)=$($_.raijinSaw)"}) -join ' ')
 Check 'the blocked control is blocked by Raijin and the allowed ones reach the network stack' (@($rows|Where-Object{($_.request -eq 'blockControl' -and ($_.raijinOutcome -ne 'blocked' -or $_.reachedNetwork)) -or ($_.request -ne 'blockControl' -and $_.request -ne 'analytics' -and ($_.raijinOutcome -ne 'allow' -or -not $_.reachedNetwork))}).Count -eq 0) 'controls'
 Check 'the analytics request never reaches the network (whichever layer stops it)' (@($rows|Where-Object{$_.request -eq 'analytics' -and $_.reachedNetwork}).Count -eq 0) (($rows|Where-Object request -eq 'analytics'|ForEach-Object{"saw=$($_.raijinSaw) $($_.errors) stand-in=$($_.standIn)"}) -join ' | ')
 Check 'each request changes the tab count by exactly what Raijin did (blocked +1, otherwise 0), and nothing changes later' (@($rows|Where-Object{$_.actualDelta -ne $_.expectedDelta -or $_.counterLate -ne $_.counterAfter}).Count -eq 0) (($rows|ForEach-Object{"$($_.request):$($_.expectedDelta)/$($_.actualDelta)"}) -join ' ')
 $ct=$extra.crossTab;$second=@($ct.secondTabTrace|Where-Object{$_ -match "^\d+`tblocked`t"}).Count
 Check 'another tab''s blocks are counted for that tab only' ($ct.firstTabAfter -eq $ct.firstTabBefore -and $ct.secondTab -eq $second) "first $($ct.firstTabBefore)->$($ct.firstTabAfter) second=$($ct.secondTab) raijinBlocks=$second"
 Check 'a navigation resets the count' ($extra.navigationReset.after -eq 0 -and $extra.navigationReset.epochAfter -gt $extra.navigationReset.epochBefore) ($extra.navigationReset|ConvertTo-Json -Compress)
 $clikBlocked=@($extra.clik.trace|Where-Object{$_ -match "`tblocked`t"}).Count
 Check 'on clik.pw the count equals the requests Raijin blocked there (its own rules lookup is not one)' ($extra.clik.counter -eq $clikBlocked -and @($extra.clik.trace|Where-Object{$_ -match "`tblocked`t.*/__raijin/rules"}).Count -eq 0) "counter=$($extra.clik.counter) raijinBlocked=$clikBlocked trace=$($extra.clik.trace -join ' | ')"
 Cmd 'library:blocked';[void](Pump 1500);Cmd 'state';[void](Pump 500);$extra.blockedLog=@([IO.File]::ReadAllLines((Join-Path $root native-library-state.txt))|Where-Object{$_ -like 'row=*'})
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 if($ws){$ws.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-NativeFixture $proc $root;[void]$proc.WaitForExit(10000)}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase;$env:RAIJIN_TEST_REQUEST_TRACE=$oldTrace
 Stop-Job $listServer,$pageServer;Remove-Job $listServer,$pageServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;strictTracking=[bool]$StrictTracking;failure=$failure;checks=$checks.ToArray();rows=$rows.ToArray();extra=$extra;
   scope='Owned profile; lists through the real maintenance worker; documents served by CDP Fetch, subresources to a closed loopback port; fault-injection request trace.'}|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $Output
}
$rows|Format-Table repeat,request,raijinSaw,raijinOutcome,standIn,errors,reachedNetwork,counterBefore,counterAfter,counterLate -AutoSize|Out-String -Width 220
