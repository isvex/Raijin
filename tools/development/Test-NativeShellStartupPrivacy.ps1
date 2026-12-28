[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[string]$LegacyExe)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-startup-privacy-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$checks=[Collections.Generic.List[object]]::new();$running=[Collections.Generic.List[object]]::new();$failure=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Prefs($cleanup,$restore=$false){"RaijinNativePreferences=10`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=Light`ndarkFrom=20:00`nlightFrom=07:00`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=$($restore.ToString().ToLowerInvariant())`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`nclearSiteOnStartup=$($cleanup.ToString().ToLowerInvariant())`nclearCacheOnStartup=$($cleanup.ToString().ToLowerInvariant())`nhistoryDays=$(if($cleanup){30}else{0})`n"}
function New-Data($name,$cleanup){$d=Join-Path $work $name;[void][IO.Directory]::CreateDirectory($d);[IO.File]::WriteAllText((Join-Path $d native-preferences.v1),(Prefs $cleanup));$d}
function Cmd($o,$text){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Fixture timeout: $text"};Start-Sleep -Milliseconds 150}
function State($o){Cmd $o state;Get-Content (Join-Path $o.data "native-startup-privacy-$($o.p.Id).txt") -Raw}
function Start-Owned($data,$extra=@()){
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home')+$extra) -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 150}
 Cmd $o state
 if(!(Test-Path (Join-Path $data "native-startup-privacy-$($p.Id).txt"))){throw 'Owned browser did not expose startup state.'};$o
}
function Wait-State($o,$phase){$s='';for($i=0;$i -lt 100;$i++){$s=State $o;if($s.StartsWith("phase=$phase;")){return $s};Start-Sleep -Milliseconds 100};throw "Startup did not reach ${phase}: $s"}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o);Start-Sleep -Milliseconds 800}
function Hits{if(Test-Path $script:hits){@(Get-Content $script:hits)}else{@()}}
function Wait-Hit($pattern){for($i=0;$i -lt 120;$i++){$lines=@(Hits|Where-Object {$_ -like $pattern});if($lines.Count){return $lines[-1]};Start-Sleep -Milliseconds 100};throw "No fixture report: $pattern"}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port";$hits=Join-Path $work hits.txt
$server=Start-Job -ArgumentList $port,$hits -ScriptBlock{param($port,$hits)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText($hits+'.ready','ready');$end=(Get-Date).AddMinutes(12)
 try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$cookie='';while($h=$r.ReadLine()){if($h -match '^Cookie:\s*(.*)'){$cookie=$Matches[1]}};$path=($line -split ' ')[1]
  [IO.File]::AppendAllText($hits,"$path|cookie=$($cookie -match 'raijin_startup=fixture')`n")
  $extra='';$type='text/html';$body='ok'
  if($path -eq '/cached.js'){$type='application/javascript';$body='window.startupCached=true;';$extra="Cache-Control: public, max-age=31536000`r`n"}
  elseif($path -notlike '/report-*'){
   if($path -eq '/seed'){$extra="Set-Cookie: raijin_startup=fixture; Path=/; Max-Age=86400`r`n";$script="localStorage.setItem('startup','fixture');"}else{$script=''}
   $name=$path.TrimStart('/');$body="<!doctype html><title>Startup fixture</title><script src='/cached.js'></script><script>$script fetch('/report-${name}?storage='+encodeURIComponent(localStorage.getItem('startup')||'no'));</script>"
  }
  $b=[Text.Encoding]::UTF8.GetBytes($body);$header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`n${extra}Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($b,0,$b.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
try{
 for($i=0;$i -lt 100 -and !(Test-Path ($hits+'.ready'));$i++){Start-Sleep -Milliseconds 100}
 $data=New-Data normal $false;$o=Start-Owned $data;Check 'default startup performs no cleanup' ((Wait-State $o Done).Contains('operations=0')) (State $o)
 Cmd $o "navigate-active:$base/seed";Check 'owned fixture seeds persistent site data' ((Wait-Hit '/report-seed?storage=fixture|cookie=True') -ne $null) 'loopback cookie and localStorage'
 Stop-Owned $o
 [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),(Prefs $true $true))
 [IO.File]::WriteAllText((Join-Path $data native-session.v1),"RaijinNativeSession=3`nactive`t0`ntab`t0`t0`t100`t0`t$base/inspect-clean`tRestore fixture`n")
 $now=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds();[IO.File]::WriteAllText((Join-Path $data native-history.v1),"RaijinNativeHistory=2`nhttps://expired.test`t$($now-60*86400)`tExpired`nhttps://recent.test`t$($now-3600)`tRecent`nhttps://unknown.test`t0`tUnknown`n")
 $beforeCache=@(Hits|Where-Object {$_ -like '/cached.js|*'}).Count
 $owner=Start-Owned $data @('--test-startup-hold');$ownerState=Wait-State $owner Owner
 Check 'first window waits before clearing or restoring a website' ($ownerState.Contains('operations=0') -and @(Hits|Where-Object {$_ -like '/inspect-clean|*'}).Count -eq 0) $ownerState
 $second=Start-Owned $data;Cmd $second "navigate-active:$base/inspect-waiter";$secondState=State $second
 Check 'second normal window waits behind the cleanup lease' ($secondState.StartsWith('phase=Elect;') -and @(Hits|Where-Object {$_ -like '/inspect-waiter|*'}).Count -eq 0) $secondState
 $private=Start-Owned $data @('--inprivate');Cmd $private "navigate-active:$base/inspect-private";$privateState=Wait-State $private Done
 Check 'private window skips normal cleanup and is not held by its lease' ($privateState.Contains('operations=0') -and $privateState.Contains('private: skipped') -and (Wait-Hit '/report-inspect-private?storage=no|cookie=False')) $privateState
 Stop-Owned $private
 $beforeCache=@(Hits|Where-Object {$_ -like '/cached.js|*'}).Count
 Cmd $owner 'startup-hold:false';$ownerState=Wait-State $owner Done;$secondState=Wait-State $second Done
 Check 'cleanup finishes both engine operations before navigation resumes' ($ownerState.Contains('operations=2') -and $ownerState.Contains('startup cleanup completed before navigation')) $ownerState
 Check 'restored website receives neither the old cookie nor old localStorage' ((Wait-Hit '/report-inspect-clean?storage=no|cookie=False') -ne $null) 'real restored request and script report'
 Check 'waiting window joins without a second cleanup' ($secondState.Contains('operations=0') -and (Wait-Hit '/report-inspect-waiter?storage=no|cookie=False')) $secondState
 $history=Get-Content (Join-Path $data native-history.v1) -Raw
 Check 'history retention removes old and unknown visits and preserves recent visits' (!$history.Contains('https://expired.test') -and !$history.Contains('https://unknown.test') -and $history.Contains('https://recent.test')) $history
 Check 'cache cleanup causes the resource to be requested again' (@(Hits|Where-Object {$_ -like '/cached.js|*'}).Count -gt $beforeCache) "before=$beforeCache after=$(@(Hits|Where-Object {$_ -like '/cached.js|*'}).Count)"
 Stop-Owned $second
 $seedCount=@(Hits|Where-Object {$_ -like '/report-seed?*'}).Count;Cmd $owner "navigate-active:$base/seed"
 for($i=0;$i -lt 100 -and @(Hits|Where-Object {$_ -like '/report-seed?*'}).Count -le $seedCount;$i++){Start-Sleep -Milliseconds 100}
 $active=Start-Owned $data;Cmd $active "navigate-active:$base/inspect-active";$activeState=Wait-State $active Done
 Check 'a new window leaves an active normal session signed in' ($activeState.Contains('active normal session: skipped') -and $activeState.Contains('operations=0') -and (Wait-Hit '/report-inspect-active?storage=fixture|cookie=True')) $activeState
 Stop-Owned $active;Stop-Owned $owner
 $badData=New-Data fail $true;$bad=Start-Owned $badData @('--test-startup-fail');Cmd $bad "navigate-active:$base/inspect-failed";$badState=Wait-State $bad Failed
 Check 'cleanup failure keeps website navigation blocked' ($badState.Contains('operations=0') -and @(Hits|Where-Object {$_ -like '/inspect-failed|*'}).Count -eq 0) $badState
 Stop-Owned $bad
 $badData=New-Data badlease $true;[void][IO.Directory]::CreateDirectory((Join-Path $badData native-startup-privacy.lease));$bad=Start-Owned $badData;$badState=Wait-State $bad Failed
 Check 'an invalid lease path fails closed' ($badState.Contains('lease could not be opened')) $badState
 Stop-Owned $bad
 $takeoverData=New-Data takeover $true;$leaving=Start-Owned $takeoverData @('--test-startup-hold');[void](Wait-State $leaving Owner)
 $waiting=Start-Owned $takeoverData;Cmd $waiting "navigate-active:$base/inspect-takeover";[void](Wait-State $waiting Elect);Stop-Owned $leaving
 $takeoverState=Wait-State $waiting Done
 Check 'a waiting window completes cleanup if the first owner exits early' ($takeoverState.Contains('operations=2') -and (Wait-Hit '/report-inspect-takeover?storage=no|cookie=False')) $takeoverState
 Stop-Owned $waiting
 if($LegacyExe){
  $legacyData=New-Data legacy $false;$old=(Prefs $false).Replace('RaijinNativePreferences=10','RaijinNativePreferences=9').Replace("clearSiteOnStartup=false`nclearCacheOnStartup=false`nhistoryDays=0`n",'');[IO.File]::WriteAllText((Join-Path $legacyData native-preferences.v1),$old)
  $legacyProcess=Start-Process $LegacyExe -ArgumentList @('--data-dir',('"'+$legacyData+'"'),'--test-open-file','--test-eager-home') -PassThru;$legacy=@{p=$legacyProcess;data=$legacyData};$running.Add($legacy)
  for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $legacyData profile-checks.txt));$i++){Start-Sleep -Milliseconds 100};Cmd $legacy state
  $seedCount=@(Hits|Where-Object {$_ -like '/report-seed?*'}).Count;Cmd $legacy "navigate-active:$base/seed"
  for($i=0;$i -lt 100 -and @(Hits|Where-Object {$_ -like '/report-seed?*'}).Count -le $seedCount;$i++){Start-Sleep -Milliseconds 100}
  [IO.File]::WriteAllText((Join-Path $legacyData native-preferences.v1),(Prefs $true));$joining=Start-Owned $legacyData;Cmd $joining "navigate-active:$base/inspect-legacy";$joined=Wait-State $joining Done
  Check 'the existing session mutex protects a live older native version' ($joined.Contains('operations=0') -and $joined.Contains('active normal session: skipped') -and (Wait-Hit '/report-inspect-legacy?storage=fixture|cookie=True')) $joined
  Stop-Owned $joining;Stop-Owned $legacy
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running.ToArray())){Stop-Owned $o};Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;legacySha256=$(if($LegacyExe){(Get-FileHash $LegacyExe).Hash}else{$null});failure=$failure;checks=$checks.ToArray();scope='Disposable profiles and loopback HTTP cookie/localStorage/cache fixtures. Real profile cleanup callbacks, restored navigation, normal-window lease coordination, private isolation, local history retention and injected fail-closed paths. Optional exact older-native session compatibility. No personal profiles or credential stores.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
