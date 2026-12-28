[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$LiveUpdates,[switch]$NoWindowUi)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$bin=Split-Path $NativeExe
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-maintenance-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$checks=[Collections.Generic.List[object]]::new();$samples=[Collections.Generic.List[object]]::new()
$p=$null;$socket=$null;$id=0;$failure=$null;$liveOutcome=$null
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$tracked=@{};$trackedNames=@{}
function Tracked-Cpu($rootPid){
 foreach($processId in (Tree $rootPid)){
  if(!$tracked.ContainsKey($processId)){try{$process=Get-Process -Id $processId -ErrorAction Stop;[void]$process.Handle;$tracked[$processId]=$process;$trackedNames[$processId]=$process.ProcessName}catch{}}
 }
 $cpu=0.0;foreach($process in $tracked.Values){try{$cpu+=$process.TotalProcessorTime.TotalSeconds}catch{}}
 [math]::Round($cpu,3)
}
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
function Hash-Bytes([byte[]]$bytes){$hash=[Security.Cryptography.SHA256]::Create();try{[BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','')}finally{$hash.Dispose()}}
function Envelope([string]$rules){
 $body=[Text.Encoding]::UTF8.GetBytes($rules);$prefix=[Collections.Generic.List[byte]]::new();$prefix.AddRange([Text.Encoding]::ASCII.GetBytes('RAIJIN02'))
 foreach($n in @($seed.EasyList,$seed.EasyPrivacy,[DateTimeOffset]::UtcNow.ToUnixTimeSeconds(),[DateTimeOffset]::UtcNow.AddHours(1).ToUnixTimeSeconds())){$prefix.AddRange([BitConverter]::GetBytes([long]$n))}
 $prefix.AddRange([BitConverter]::GetBytes([int]$body.Length));$result=[Collections.Generic.List[byte]]::new();$result.AddRange($prefix.ToArray())
 $digest=Hash-Bytes ([byte[]]($prefix.ToArray()+$body));$result.AddRange([Text.Encoding]::ASCII.GetBytes($digest));$result.AddRange($body);$result.ToArray()
}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock {
 param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){
  if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};while($r.ReadLine()){}
   $body=if($line -match '/(old|new)-fetch'){'NETWORK'}else{@'
<!doctype html><title>Owned maintenance fixture</title><script>window.token='kept';window.earlyNew=fetch('/new-fetch').then(r=>r.text());</script>
<div class=old-hidden>old</div><div class=new-hidden>new</div><div class=generic-old>old generic</div><div class=generic-new>new generic</div><iframe src=/frame id=fixtureframe></iframe>
'@}
   if($line -match '^GET /frame '){$body=$body.Replace('<iframe src=/frame id=fixtureframe></iframe>','')}
   $b=[Text.Encoding]::UTF8.GetBytes($body);$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n")
   $s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
  }catch{}finally{$c.Dispose()}
 }}finally{$l.Stop()}
}
$seed=Get-Content (Join-Path $bin PublicRuleFixture/public-rules.json) -Raw|ConvertFrom-Json
$rulesA="! Raijin generic projection: 1`n||pagead2.googlesyndication.com^`nmaint.localhost##.old-hidden`n##.generic-old`nmaint.localhost##+js(no-fetch-if, /old-fetch)`nmaint.localhost##+js(json-prune-xhr-response, owned.old)`n"
$rulesB="! Raijin generic projection: 1`n||pagead2.googlesyndication.com^`nmaint.localhost##.new-hidden`n##.generic-new`nmaint.localhost##+js(no-fetch-if, /new-fetch)`nmaint.localhost##+js(json-prune-xhr-response, owned.new)`n"
function Cache($profile,$rules,[long]$easy=$seed.EasyList){
 $filters=Join-Path $profile NativeFilters;[void][IO.Directory]::CreateDirectory($filters)
 $bytes=[Text.Encoding]::UTF8.GetBytes($rules)
 @{Schema=1;EasyList=$easy;EasyPrivacy=$seed.EasyPrivacy;CheckedUtc=[DateTimeOffset]::UtcNow.ToString('o');Sha256=(Hash-Bytes $bytes);Rules=[Convert]::ToBase64String($bytes)}|ConvertTo-Json|Set-Content (Join-Path $filters public-rules.json)
 Copy-Item -LiteralPath (Join-Path $bin PublicRuleFixture/supplement-index.json) -Destination $filters -Force
}
# The worker is the browser's own executable started with --maintenance (ADR 0056); it is a GUI program, so wait for it explicitly.
function Export($profile){
 $worker=Start-Process $NativeExe -ArgumentList @('--maintenance','--normal-data-dir',('"'+$profile+'"'),'--export-only') -Wait -PassThru -WindowStyle Hidden
 $worker.ExitCode
}
function Eval($js){$r=Cdp $script:socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true;awaitPromise=$true};if($r.error -or $r.result.exceptionDetails){throw ('Fixture script failed: '+($r|ConvertTo-Json -Depth 4 -Compress))};$r.result.result.value}
function Wait-Js($js){for($i=0;$i -lt 100;$i++){try{if(Eval $js){return}}catch{};Start-Sleep -Milliseconds 250};throw "Fixture condition timed out: $js"}
function Launch($profile,[switch]$Private){
 $script:currentFixtureProfile=$profile; $debug=Free-Port
 Remove-Item (Join-Path $profile native-session.v1) -ErrorAction Ignore # Every launch starts on a new tab: a saved session would restore the previous fixture page
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --host-resolver-rules=`"MAP maint.localhost 127.0.0.1`" --no-proxy-server"
 $mode=if($Private){@('--private')}else{@()}
 $script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$profile+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native controller missing.'}
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 Wait-Js "document.title==='New tab'"
}
function Go($suffix){[void](Cdp $script:socket ([ref]$script:id) Page.navigate @{url="http://maint.localhost:$port/$suffix"});Wait-Js "document.title==='Owned maintenance fixture'&&!!document.getElementById('fixtureframe')";Start-Sleep -Seconds 1}
function Stop-Browser{
 if($script:socket){$script:socket.Dispose();$script:socket=$null}
 if($script:p -and !$script:p.HasExited){if($NoWindowUi){Stop-NativeFixture $script:p $script:currentFixtureProfile}else{[void]$script:p.CloseMainWindow()};if(!$script:p.WaitForExit(10000)){foreach($child in (Tree $script:p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 $script:p=$null;Start-Sleep -Seconds 2
}
try{
 $profile=Join-Path $root hot-update
 Cache $profile $rulesA
 Check 'Rust worker exports a validated owned cache' ((Export $profile) -eq 0) 'same cache, projection and canary rules as WPF'
 $snapshot=Join-Path $profile NativeFilters/native-rules.snapshot
 Check 'snapshot exists with bounded binary header' ((Get-Item $snapshot).Length -eq (108+[Text.Encoding]::UTF8.GetByteCount($rulesA))) 'RAIJIN02 envelope'
 $beforeHash=(Get-FileHash $snapshot).Hash
 $lease=[IO.File]::Open((Join-Path $profile NativeFilters/native-maintenance.lock),[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
 try{Check 'second worker refuses a busy cross-process lease' ((Export $profile) -eq 2) 'no second update'}finally{$lease.Dispose()}
 Check 'busy lease does not replace snapshot' ((Get-FileHash $snapshot).Hash -eq $beforeHash) 'same bytes'
 $refused=Join-Path $root refused-private
 $private_worker=Start-Process $NativeExe -ArgumentList @('--maintenance','--private',('"'+$refused+'"')) -Wait -PassThru -WindowStyle Hidden
 Check 'worker refuses private command before writing' ($private_worker.ExitCode -eq 3 -and !(Test-Path $refused)) 'no private worker/cache'
 Launch $profile;Go start
 Wait-Js "getComputedStyle(document.querySelector('.old-hidden')).display==='none'&&getComputedStyle(document.querySelector('.generic-old')).display==='none'"
 Check 'startup reads snapshot cosmetics and generic index' (Eval "getComputedStyle(document.querySelector('.new-hidden')).display!=='none'") 'generation A'
 Check 'startup reads snapshot scriptlets' ((Eval "fetch('/old-fetch').then(r=>r.text())") -eq '') 'old fetch blocked'
 $timeOrigin=Eval 'performance.timeOrigin'
 [void](Eval "window.requestChurn=setInterval(()=>fetch('/owned-request-churn').catch(()=>{}),25)")
 Cache $profile $rulesB
 Check 'library scriptlet runs at document start, page and frame' (Eval "(window.hooked=w=>!/native code/.test(Function.prototype.toString.call(w.XMLHttpRequest)),window.keptXhr=XMLHttpRequest,fixtureframe.contentWindow.keptXhr=fixtureframe.contentWindow.XMLHttpRequest,hooked(window)&&hooked(fixtureframe.contentWindow))") 'XMLHttpRequest hooked by the library'
 Check 'new cache compiles through the same projection policy' ((Export $profile) -eq 0) 'generation B'
 Wait-Js "getComputedStyle(document.querySelector('.new-hidden')).display==='none'&&getComputedStyle(document.querySelector('.generic-new')).display==='none'"
 [void](Eval 'clearInterval(window.requestChurn)')
 Check 'request callbacks survive engine swap while requests are active' (!$p.HasExited) 'owned 25 ms request churn during replacement'
 Check 'live reload removes previous site and generic rules' (Eval "getComputedStyle(document.querySelector('.old-hidden')).display!=='none'&&getComputedStyle(document.querySelector('.generic-old')).display!=='none'") 'no stale styles'
 Check 'live reload keeps current document' ((Eval 'performance.timeOrigin') -eq $timeOrigin -and (Eval 'window.token') -eq 'kept') 'no navigation'
 Check 'live reload replaces scriptlet revision' ((Eval "fetch('/new-fetch').then(r=>r.text())") -eq '' -and (Eval "fetch('/old-fetch').then(r=>r.text())") -eq 'NETWORK') 'new blocked; old restored'
 Wait-Js "fixtureframe.contentDocument&&getComputedStyle(fixtureframe.contentDocument.querySelector('.new-hidden')).display==='none'"
 Check 'existing frame receives live cosmetic/scriptlet policy' ((Eval "fixtureframe.contentWindow.fetch('/new-fetch').then(r=>r.text())") -eq '') 'same-origin frame'
 # Its hooks cannot be removed: run again in an open page, they would stack up with every list update (a YouTube tab left open for days).
 Check 'live reload never runs library scriptlets a second time' (Eval "XMLHttpRequest===keptXhr&&fixtureframe.contentWindow.XMLHttpRequest===fixtureframe.contentWindow.keptXhr") 'same hook, page and frame'
 Go after
 Check 'future document-created registration uses new policy' ((Eval 'earlyNew') -eq '') 'early fetch'
 $good=[IO.File]::ReadAllBytes($snapshot)
 $bad=$good.Clone();$bad[$bad.Length-1]=$bad[$bad.Length-1] -bxor 1;[IO.File]::WriteAllBytes($snapshot,$bad)
 Start-Sleep -Seconds 22
 Check 'corrupt live snapshot retains working in-memory policy' ((Eval "fetch('/new-fetch').then(r=>r.text())") -eq '') 'no live fallback rollback'
 [IO.File]::WriteAllBytes($snapshot,$good)
 Cache $profile $rulesA ($seed.EasyList-1)
 $hash=(Get-FileHash $snapshot).Hash
 Check 'worker refuses a cache below bundled publisher floor' ((Export $profile) -eq 1) 'rollback refused'
 Check 'rollback attempt retains exported snapshot' ((Get-FileHash $snapshot).Hash -eq $hash) 'same bytes'
 Stop-Browser
 # Startup recovery may use the last good backup; live reload above may not.
 [IO.File]::WriteAllBytes(($snapshot+'.bak'),$good);[IO.File]::WriteAllBytes($snapshot,$bad)
 Launch $profile;Go recovery
 Check 'startup recovers valid snapshot backup' ((Eval "fetch('/new-fetch').then(r=>r.text())") -eq '') 'generation B backup'
 Stop-Browser
 $semantic=Join-Path $root semantic-invalid
 [void][IO.Directory]::CreateDirectory((Join-Path $semantic NativeFilters))
 $semanticPath=Join-Path $semantic NativeFilters/native-rules.snapshot
 [IO.File]::WriteAllBytes($semanticPath,(Envelope "! Raijin generic projection: 1`n||example.com/ordinary.js^`n"))
 $semanticHash=(Get-FileHash $semanticPath).Hash
 Launch $semantic -Private
 $expected=(Get-FileHash (Join-Path $bin Assets/UnifiedRules.txt)).Hash
 Check 'hash-valid cache failing canary falls back to verified bundled protection' ((Get-Content (Join-Path $semantic maintenance-checks.txt) -Raw) -match ('active-rules='+$expected)) 'private startup; no unprotected fallback'
 Stop-Browser
 Check 'private invalid-cache fallback does not rewrite cache' ((Get-FileHash $semanticPath).Hash -eq $semanticHash) 'read-only recovery'
 $private=Join-Path $root private-only
 Launch $private -Private
 $socket.Dispose();$script:socket=$null
 Start-Sleep -Seconds 32
 $workers=@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -and $_.CommandLine.Contains('--maintenance') -and $_.CommandLine.Contains($private)})
 Check 'private host starts no maintenance worker' ($workers.Count -eq 0) 'private-only process sample'
 Check 'private host writes no public-cache/cadence directory' (!(Test-Path (Join-Path $private NativeFilters))) 'normal-only write boundary'
 Check 'private trace has no worker launch or refusal' (!((Get-Content (Join-Path $private maintenance-checks.txt) -Raw) -match 'worker-')) 'guard before helper verification/spawn'
 Stop-Browser
 if($LiveUpdates){
  $live=Join-Path $root live-normal
  Launch $live;$socket.Dispose();$script:socket=$null
  $watch=[Diagnostics.Stopwatch]::StartNew();$baseline=Get-TreeStats $p.Id;$baselineCpu=Tracked-Cpu $p.Id;$done=$false
  for($i=0;$i -lt 130 -and !$done;$i++){
   $stats=Get-TreeStats $p.Id;$workers=@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -and $_.CommandLine.Contains('--maintenance') -and $_.CommandLine.Contains($live)})
   $samples.Add(@{seconds=[math]::Round($watch.Elapsed.TotalSeconds,2);privateMB=$stats.privateMB;cpuSeconds=$stats.cpuSeconds;observedLifetimeCpu=Tracked-Cpu $p.Id;byRole=$stats.byRole;workers=$workers.Count})
   $trace=Get-Content (Join-Path $live maintenance-checks.txt) -Raw
   $done=([regex]::Matches($trace,'active-rules=')).Count -ge 2 -and $trace -match 'worker-exit='
   if(!$done){Start-Sleep -Seconds 1}
  }
  Check 'normal host runs and retires bounded publisher worker' $done 'the browser''s own maintenance worker and the approved public publishers'
  $trace=Get-Content (Join-Path $live maintenance-checks.txt) -Raw
  $bytes=[IO.File]::ReadAllBytes((Join-Path $live NativeFilters/native-rules.snapshot))
  $liveOutcome=if($trace -match 'worker-exit=0'){ 'updated-or-current' }else{'deferred-existing-retained'}
  Check 'live worker uses six-hour success or one-hour retry schedule' ([BitConverter]::ToInt64($bytes,32) -gt [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()) $liveOutcome
  Check 'live worker process exits after cycle' (@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -and $_.CommandLine.Contains('--maintenance') -and $_.CommandLine.Contains($live)}).Count -eq 0) 'no resident worker'
  $processCpu=@(foreach($processId in $tracked.Keys){try{$process=$tracked[$processId];@{id=$processId;name=$trackedNames[$processId];seconds=$process.TotalProcessorTime.TotalSeconds;exited=$process.HasExited;error=$null}}catch{@{id=$processId;error=$_.Exception.Message}}})
  $liveSummary=@{outcome=$liveOutcome;baselineMB=$baseline.privateMB;sampledPeakMB=($samples.privateMB|Measure-Object -Maximum).Maximum;liveProcessesCpuAtLastSample=$samples[-1].cpuSeconds;observedCycleCpuDelta=[math]::Round($samples[-1].observedLifetimeCpu-$baselineCpu,3);trackedProcesses=$tracked.Count;processCpu=$processCpu;cpuMethod='Retained handles to observed tree processes include retired worker CPU; very short unobserved processes may be missed.';seconds=$samples[-1].seconds;easyList=[BitConverter]::ToInt64($bytes,8);easyPrivacy=[BitConverter]::ToInt64($bytes,16);checkedUnix=[BitConverter]::ToInt64($bytes,24);nextCheckUnix=[BitConverter]::ToInt64($bytes,32);activeRulesSha256=(Hash-Bytes $bytes[108..($bytes.Length-1)]);trace=$trace}
  Stop-Browser
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 foreach($process in $tracked.Values){$process.Dispose()}
 $serverState=[string]$server.State;Stop-Job $server;Remove-Job $server
 @{schema=1;noWindowUi=[bool]$NoWindowUi;nativeSha256=(Get-FileHash $NativeExe).Hash;completed=(!$failure);error=$failure;checks=$checks.ToArray();live=$liveSummary;resourceSamples=$samples.ToArray();fixtureServerState=$serverState;scope='Owned small canary-valid rule-cache fixtures exercise the same shared WPF cache/compile policy and native live swap. No personal browser data or TLS bypass. Live option uses only WPF approved publishers; sampled resource peak is observational, not a guaranteed maximum.'}|ConvertTo-Json -Depth 8|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
