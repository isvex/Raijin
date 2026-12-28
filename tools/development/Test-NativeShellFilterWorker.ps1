[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The filter-list maintenance worker (ADR 0056) end to end, as a real process: RaijinNative.exe --maintenance, a short-lived child of
# a running browser window, against a loopback stand-in for the eight publishers (RAIJIN_TEST_LISTS_BASE, honoured only with
# --test-open-file). Owned data folders and loopback only; the real publishers are never contacted.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-filterworker-'+[guid]::NewGuid().ToString('N'));$ctl=Join-Path $work control;[void][IO.Directory]::CreateDirectory($ctl)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$parents=@();$samples=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$ids='easylist','easyprivacy','ubo-filters','ubo-privacy','ubo-badware','ubo-unbreak','peter-lowe','easylist-cookie','ubo-quickfixes','urlhaus'
# The cookie list carries one included file, asked for right after it.
$asked=@($ids|ForEach-Object{$_;if($_ -eq 'easylist-cookie'){'easylist-cookie-include'}})
function Stamp([double]$minutes=0){[DateTime]::UtcNow.AddMinutes($minutes).ToString('yyyyMMddHHmm')}
function Rules($id,[int]$count){(1..$count|ForEach-Object{"||$id-$_.example^"}) -join "`n"}
# A publisher list: with the [Adblock] header and ! Version (EasyList style), or without either (uBlock Origin / Peter Lowe style).
function Put-List($id,[string]$version,[int]$count,[string]$extra='',[switch]$Bare,[string]$modified){
 $body=if($Bare){"! Title: $id`n"+$(if($modified){"! Last modified: $modified`n"}else{''})+(Rules $id $count)+"`n$extra`n"}else{"[Adblock Plus 2.0]`n! Version: $version`n! Title: $id`n"+(Rules $id $count)+"`n$extra`n"}
 [IO.File]::WriteAllText((Join-Path $ctl "list-$id.txt"),$body,[Text.UTF8Encoding]::new($false))
}
function Set-Mode($id,[string]$mode){if($mode){[IO.File]::WriteAllText((Join-Path $ctl "mode-$id.txt"),$mode)}else{Remove-Item (Join-Path $ctl "mode-$id.txt") -ErrorAction Ignore}}
function Set-Modified($id,$when){if($when){[IO.File]::WriteAllText((Join-Path $ctl "lm-$id.txt"),$when.ToUniversalTime().ToString('R'))}else{Remove-Item (Join-Path $ctl "lm-$id.txt") -ErrorAction Ignore}}
function Reset-Lists([string]$version){
 Put-List 'easylist' $version 1100 "||pagead2.googlesyndication.com^`n";Put-List 'easyprivacy' $version 1100
 Put-List 'ubo-filters' $version 1100;Put-List 'ubo-badware' $version 1100;Put-List 'peter-lowe' $version 1100;Put-List 'easylist-cookie' $version 1100
 [IO.File]::WriteAllText((Join-Path $ctl 'list-easylist-cookie-include.txt'),"! uBlock Origin half`nincluded.example##.consent-banner`n",[Text.UTF8Encoding]::new($false));Set-Mode 'easylist-cookie-include' ''
 Put-List 'ubo-privacy' '' 600 -Bare -modified ([DateTime]::UtcNow.AddHours(-2).ToString('R'));Put-List 'ubo-unbreak' '' 400 -Bare
 foreach($id in $ids){Set-Mode $id '';Set-Modified $id $null}
 Set-Modified 'ubo-unbreak' ([DateTime]::UtcNow.AddHours(-3))
}
# The worker runs from a copy of the package with a small bundled seed of its own (the real seed has about a hundred thousand
# network rules, and a refresh with far fewer is refused as a coverage loss, which is itself what the worker must do).
$suppliedExe=$NativeExe;$pkg=Join-Path $work package;robocopy (Split-Path $NativeExe) $pkg /E /XD verification /NFL /NDL /NJH /NJS /NP|Out-Null;$NativeExe=Join-Path $pkg RaijinNative.exe
$seedText="! Raijin generic projection: 1`n||pagead2.googlesyndication.com^`n"+(Rules 'seed' 1200)+"`n";$seedBytes=[Text.UTF8Encoding]::new($false).GetBytes($seedText)
$sha=[Security.Cryptography.SHA256]::Create();try{$seedHash=[BitConverter]::ToString($sha.ComputeHash($seedBytes)).Replace('-','')}finally{$sha.Dispose()}
[IO.File]::WriteAllBytes((Join-Path $pkg Assets/UnifiedRules.txt),$seedBytes)
[IO.File]::WriteAllText((Join-Path $pkg Assets/UnifiedRules.provenance.json),('{"compiledSha256":"'+$seedHash+'","easyList":202601010000,"easyPrivacy":202601010000,"sources":[{"version":202601010000}]}'),[Text.UTF8Encoding]::new($false))
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port
$server=Start-Job -ArgumentList $port,$ctl -ScriptBlock{
 param($port,$ctl)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};$h=@{};while($x=$r.ReadLine()){$k,$v=$x -split ':\s*',2;$h[$k.ToLowerInvariant()]=$v}
   $id=($line -split ' ')[1].Trim('/');[IO.File]::AppendAllText((Join-Path $ctl 'requests.txt'),"$id|$($h['user-agent'])|$($h['cookie'])|$($h['authorization'])|$($h['accept-encoding'])`n")
   $mode=if(Test-Path (Join-Path $ctl "mode-$id.txt")){[IO.File]::ReadAllText((Join-Path $ctl "mode-$id.txt")).Trim()}else{''}
   $file=Join-Path $ctl "list-$id.txt";$lm=if(Test-Path (Join-Path $ctl "lm-$id.txt")){"Last-Modified: $([IO.File]::ReadAllText((Join-Path $ctl "lm-$id.txt")))`r`n"}else{''}
   $body=if(Test-Path $file){[IO.File]::ReadAllBytes($file)}else{[byte[]]@()}
   $status='200 OK';$extra='';$length=$body.Length
   switch($mode){'404'{$status='404 Not Found';$body=[byte[]]@();$length=0}'500'{$status='500 Internal Server Error';$body=[byte[]]@();$length=0}'redirect'{$status='302 Found';$extra="Location: https://example.invalid/x`r`n";$body=[byte[]]@();$length=0}'encoded'{$extra="Content-Encoding: gzip`r`n"}'identity'{$extra="Content-Encoding:  IdEnTiTy `r`n"}'truncated'{$length+=64}'huge'{$length=9*1024*1024;$body=[byte[]]@()}'slow'{Start-Sleep -Seconds 25}}
   if($mode -eq 'slow-short'){Start-Sleep -Milliseconds 600}
   $head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: text/plain`r`n${lm}${extra}Content-Length: $length`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length);if($body.Length){$s.Write($body,0,$body.Length)}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$oldBase=$env:RAIJIN_TEST_LISTS_BASE;$env:RAIJIN_TEST_LISTS_BASE="http://127.0.0.1:$port"
function Start-Parent{$d=Join-Path $work ('parent-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$d+'"'),'--test-open-file') -PassThru;[void](Wait-Window $p 30);$script:parents+=@{p=$p;data=$d};$p}
function Run-Worker($data,[string[]]$arguments,[int]$limit=120){
 $watch=[Diagnostics.Stopwatch]::StartNew();$w=Start-Process $NativeExe -ArgumentList $arguments -PassThru -WindowStyle Hidden;$peak=0
 while(!$w.HasExited -and $watch.Elapsed.TotalSeconds -lt $limit){try{$w.Refresh();$peak=[Math]::Max($peak,$w.WorkingSet64)}catch{};Start-Sleep -Milliseconds 40}
 if(!$w.HasExited){$w.Kill()};[void]$w.WaitForExit(5000)
 [pscustomobject]@{exit=$w.ExitCode;seconds=[math]::Round($watch.Elapsed.TotalSeconds,2);peakMB=[math]::Round($peak/1MB,1)}
}
function Update($data,$parent,[switch]$Export){
 $a=@('--maintenance','--normal-data-dir',('"'+$data+'"'));if($Export){$a+='--export-only'}else{$a+=@('--parent',"$($parent.Id)",'--parent-start',"$($parent.StartTime.ToFileTimeUtc())")};$a+='--test-open-file'
 $r=Run-Worker $data $a;$samples.Add(@{exit=$r.exit;seconds=$r.seconds;peakMB=$r.peakMB});$r
}
function Requests{if(Test-Path (Join-Path $ctl requests.txt)){@(Get-Content (Join-Path $ctl requests.txt))}else{@()}}
function Clear-Requests{Remove-Item (Join-Path $ctl requests.txt) -ErrorAction Ignore}
function Snap($data){$path=Join-Path $data NativeFilters/native-rules.snapshot;if(!(Test-Path $path)){return $null};[byte[]]$b=[IO.File]::ReadAllBytes($path)
 $sha=[Security.Cryptography.SHA256]::Create();try{$signed=[byte[]]($b[0..43]+$b[108..($b.Length-1)]);$digest=[BitConverter]::ToString($sha.ComputeHash($signed)).Replace('-','')}finally{$sha.Dispose()}
 [pscustomobject]@{valid=([Text.Encoding]::ASCII.GetString($b[0..7]) -eq 'RAIJIN02' -and [BitConverter]::ToInt32($b,40) -eq $b.Length-108 -and [Text.Encoding]::ASCII.GetString($b[44..107]).ToUpperInvariant() -eq $digest);easy=[BitConverter]::ToInt64($b,8);privacy=[BitConverter]::ToInt64($b,16);checked=[BitConverter]::ToInt64($b,24);next=[BitConverter]::ToInt64($b,32);rules=[Text.Encoding]::UTF8.GetString($b,108,$b.Length-108);hash=(Get-FileHash $path).Hash}}
function Make-Due($data){ # As if the last success was eight hours ago and no attempt was recorded
 $cache=Join-Path $data NativeFilters/public-rules.json;$text=[IO.File]::ReadAllText($cache);$text=[regex]::Replace($text,'"CheckedUtc":"[^"]+"','"CheckedUtc":"'+[DateTime]::UtcNow.AddHours(-8).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00"');[IO.File]::WriteAllText($cache,$text,[Text.UTF8Encoding]::new($false))
 Remove-Item (Join-Path $data NativeFilters/public-update-attempt.json) -ErrorAction Ignore
}
try{
 $parent=Start-Parent;$data=Join-Path $work profile;$f=Join-Path $data NativeFilters
 $v1=Stamp -10;Reset-Lists $v1;Set-Mode 'easylist' 'identity'
 # --- 1. A first update from the publishers
 $r=Update $data $parent;$s=Snap $data;$req=Requests
 Check 'a first update downloads each publisher once and accepts identity encoding' ($r.exit -eq 0 -and $req.Count -eq $asked.Count -and @($asked|Where-Object {$req[$asked.IndexOf($_)] -like "$_|*"}).Count -eq $asked.Count) "exit=$($r.exit) requests=$($req.Count) $($r.seconds)s peak=$($r.peakMB)MB"
 Check 'requests identify the maintenance client and send no cookies, credentials or compression' (@($req|Where-Object {$_ -like '*|Raijin/1.0 (filter-maintenance)|||'}).Count -eq $asked.Count) ($req[0])
 Check 'the included half of the cookie list reaches the rules' ($s.rules.Contains('included.example##.consent-banner')) 'included'
 Check 'the verified snapshot carries the publisher versions and the rules' ($s -and $s.valid -and $s.easy -eq [long]$v1 -and $s.privacy -eq [long]$v1 -and $s.rules.StartsWith("! Raijin generic projection: 1`n") -and $s.rules.Contains('||easylist-7.example^') -and $s.rules.Contains('||peter-lowe-9.example^') -and $s.checked -gt 0 -and $s.next -gt $s.checked) "easy=$($s.easy) checked=$($s.checked) next=$($s.next)"
 $parts=[ordered]@{cache=(Test-Path (Join-Path $f public-rules.json));supplements=(Test-Path (Join-Path $f supplement-lists.json));index=(Test-Path (Join-Path $f supplement-index.json));attempt=(Test-Path (Join-Path $f public-update-attempt.json));schema=((Get-Content (Join-Path $f public-rules.json) -Raw|ConvertFrom-Json).Schema -eq 1);versions=(@((Get-Content (Join-Path $f supplement-index.json) -Raw|ConvertFrom-Json).PSObject.Properties).Count -eq 6)}
 Check 'public cache, supplements and attempt record are written in the WPF formats' (@($parts.Values|Where-Object {!$_}).Count -eq 0) (($parts.GetEnumerator()|ForEach-Object{"$($_.Key)=$($_.Value)"}) -join ' ')
 $index=Get-Content (Join-Path $f supplement-index.json) -Raw|ConvertFrom-Json
 Check 'a list without a version takes its own Last modified date, else the HTTP date' ($index.'ubo-privacy' -eq [long]([DateTime]::UtcNow.AddHours(-2).ToString('yyyyMMddHHmm')) -and $index.'ubo-unbreak' -eq [long]([DateTime]::UtcNow.AddHours(-3).ToString('yyyyMMddHHmm'))) "privacy=$($index.'ubo-privacy') unbreak=$($index.'ubo-unbreak')"
 Check 'the worker is short-lived and small' ($r.seconds -lt 40 -and $r.peakMB -lt 160 -and @(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -and $_.CommandLine.Contains('--maintenance') -and $_.CommandLine.Contains($data)}).Count -eq 0) "$($r.seconds)s, peak $($r.peakMB) MB"
 # --- 2. Cadence: a recent success needs no network
 Clear-Requests;$before=(Snap $data).hash;$r=Update $data $parent
 Check 'a recent success does not contact the publishers again' ($r.exit -eq 0 -and (Requests).Count -eq 0 -and (Snap $data).hash -eq $before) "exit=$($r.exit) requests=$((Requests).Count)"
 Make-Due $data;Clear-Requests;[IO.File]::WriteAllText((Join-Path $f public-update-attempt.json),('{"Schema":1,"AttemptUtc":"'+[DateTime]::UtcNow.AddMinutes(-20).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00"}'))
 $r=Update $data $parent;Check 'a recent attempt waits an hour even when the lists are stale' ((Requests).Count -eq 0 -and $r.exit -eq 5) "exit=$($r.exit) requests=$((Requests).Count)"
 # --- 3. A newer publisher version replaces the rules
 $v2=Stamp 1;Put-List 'easylist' $v2 1100 "||pagead2.googlesyndication.com^`n||brand-new.example^`n";Make-Due $data;Clear-Requests
 $r=Update $data $parent;$s2=Snap $data
 Check 'a newer version replaces the rules, the snapshot and the cache' ($r.exit -eq 0 -and $s2.easy -eq [long]$v2 -and $s2.rules.Contains('||brand-new.example^') -and $s2.hash -ne $before -and $s2.valid) "exit=$($r.exit) easy=$($s2.easy)"
 Check 'the previous snapshot is kept as the backup' ((Test-Path (Join-Path $f native-rules.snapshot.bak))) 'native-rules.snapshot.bak'
 # --- 4. A supplement that fails never holds back the core lists; its last good copy is reused
 Set-Mode 'easylist-cookie-include' '500';Set-Mode 'ubo-filters' '404';Put-List 'easyprivacy' (Stamp 2) 1100 "||second-privacy.example^`n";Make-Due $data;Clear-Requests
 $r=Update $data $parent;$s3=Snap $data
 Check 'an unreachable supplement keeps its last good copy while the core lists update' ($r.exit -eq 0 -and $s3.rules.Contains('||second-privacy.example^') -and $s3.rules.Contains('||ubo-filters-5.example^') -and $s3.rules.Contains('||easylist-cookie-5.example^') -and $s3.rules.Contains('included.example##.consent-banner')) "exit=$($r.exit)"
 Set-Mode 'ubo-filters' ''
 Put-List 'ubo-badware' (Stamp -2000) 1100;Make-Due $data;$r=Update $data $parent;$s4=Snap $data
 Check 'a supplement older than the stored version is refused and its stored copy is used' ($r.exit -eq 0 -and $s4.rules.Contains('||ubo-badware-3.example^')) "exit=$($r.exit)"
 Put-List 'ubo-badware' (Stamp -5) 1100
 # --- 5. A failing core list defers the whole update and keeps the current protection
 foreach($case in @(@('easyprivacy','500','a server error on a core list'),@('easylist','redirect','a redirect (publishers must answer directly)'),@('easylist','encoded','a content-encoded response'),@('easylist','truncated','a response shorter than Content-Length'),@('easylist','huge','a response declaring more than 8 MiB'))){
  Set-Mode $case[0] $case[1];Make-Due $data;$was=Snap $data;$cacheBefore=(Get-FileHash (Join-Path $f public-rules.json)).Hash;$r=Update $data $parent;$now=Snap $data
  Check "$($case[2]) defers the update and keeps the same rules and cache" ($r.exit -eq 5 -and $now.valid -and $now.rules -ceq $was.rules -and $now.easy -eq $was.easy -and $now.privacy -eq $was.privacy -and (Get-FileHash (Join-Path $f public-rules.json)).Hash -eq $cacheBefore) "exit=$($r.exit)"
  Set-Mode $case[0] ''
 }
 Put-List 'easylist' (Stamp -60) 1100 "||pagead2.googlesyndication.com^`n";Make-Due $data;$was=Snap $data;$r=Update $data $parent;$now=Snap $data
 Check 'a core list older than the stored version is refused as a rollback' ($r.exit -eq 5 -and $now.rules -ceq $was.rules -and $now.easy -eq $was.easy) "exit=$($r.exit)"
 Put-List 'easylist' (Stamp 3) 1100 "||pagead2.googlesyndication.com^`n";Put-List 'easyprivacy' (Stamp 3) 1100;Make-Due $data;$r=Update $data $parent
 Check 'the next good cycle recovers' ($r.exit -eq 0 -and (Snap $data).valid) "exit=$($r.exit)"
 # --- 6. Process and file boundaries
 $other=Join-Path $work other;$a=@('--maintenance','--normal-data-dir',('"'+$other+'"'),'--parent',"$($parent.Id)",'--parent-start',"$($parent.StartTime.ToFileTimeUtc()+1)",'--test-open-file')
 $r=Run-Worker $other $a;Check 'a parent with another start time is refused before anything is written' ($r.exit -eq 3 -and !(Test-Path $other)) "exit=$($r.exit)"
 $shell=Start-Process powershell -ArgumentList '-NoProfile','-Command','Start-Sleep 30' -PassThru -WindowStyle Hidden
 try{$a=@('--maintenance','--normal-data-dir',('"'+$other+'"'),'--parent',"$($shell.Id)",'--parent-start',"$($shell.StartTime.ToFileTimeUtc())",'--test-open-file');$r=Run-Worker $other $a
  Check 'a parent that is not this program is refused' ($r.exit -eq 3 -and !(Test-Path $other)) "exit=$($r.exit)"}finally{$shell.Kill()}
 $r=Run-Worker $other @('--maintenance','--normal-data-dir',('"'+$other+'"'),'--test-open-file');Check 'without a parent (and not export-only) the worker refuses to start' ($r.exit -eq 3 -and !(Test-Path $other)) "exit=$($r.exit)"
 $r=Run-Worker $other @('--maintenance','--private',('"'+$other+'"'));Check 'a private request is refused' ($r.exit -eq 3 -and !(Test-Path $other)) "exit=$($r.exit)"
 $target=Join-Path $work junction-target;[void][IO.Directory]::CreateDirectory($target);$link=Join-Path $work junction;[void](New-Item -ItemType Junction -Path $link -Target $target)
 try{$r=Update (Join-Path $link profile) $parent;Check 'a profile reached through a junction is refused and nothing is written' ($r.exit -eq 1 -and @(Get-ChildItem $target -Recurse -Force).Count -eq 0) "exit=$($r.exit)"}finally{[IO.Directory]::Delete($link)}
 $busy=Join-Path $work busy;[void][IO.Directory]::CreateDirectory((Join-Path $busy NativeFilters));$lease=[IO.File]::Open((Join-Path $busy NativeFilters/native-maintenance.lock),[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
 try{Clear-Requests;$r=Update $busy $parent;Check 'a second worker refuses a busy lease without contacting anyone' ($r.exit -eq 2 -and (Requests).Count -eq 0) "exit=$($r.exit)"}finally{$lease.Dispose()}
 # --- 7. The worker ends with its parent
 $slow=Join-Path $work slow;Set-Mode 'easylist' 'slow';$mortal=Start-Parent;$a=@('--maintenance','--normal-data-dir',('"'+$slow+'"'),'--parent',"$($mortal.Id)",'--parent-start',"$($mortal.StartTime.ToFileTimeUtc())",'--test-open-file')
 $w=Start-Process $NativeExe -ArgumentList $a -PassThru -WindowStyle Hidden;Start-Sleep -Seconds 4;$alive=!$w.HasExited
 $mortalData=($parents|Where-Object {$_.p.Id -eq $mortal.Id}).data;Stop-NativeFixture $mortal $mortalData;[void]$mortal.WaitForExit(15000);$watch=[Diagnostics.Stopwatch]::StartNew()
 [void]$w.WaitForExit(20000);Check 'the worker ends within seconds of its parent and leaves no snapshot' ($alive -and $w.HasExited -and $w.ExitCode -eq 4 -and $watch.Elapsed.TotalSeconds -lt 15 -and !(Test-Path (Join-Path $slow NativeFilters/native-rules.snapshot))) "alive-before=$alive exit=$($w.ExitCode) after=$([math]::Round($watch.Elapsed.TotalSeconds,1))s"
 Set-Mode 'easylist' ''
 # --- 8. Export-only (the browser's own cache check) and the bundled seed
 $seed=Join-Path $work seed;$r=Update $seed $parent -Export;$ss=Snap $seed
 Check 'export-only builds a verified snapshot from the bundled seed without the network' ($r.exit -eq 5 -and $ss.valid -and $ss.checked -eq 0 ) "exit=$($r.exit) checked=$($ss.checked)"
 # Audit regressions use the existing owned publisher stand-in and real workers.
 $refreshVersion=Stamp 10;Reset-Lists $refreshVersion
 Set-Mode 'easylist' 'slow-short';Make-Due $data
 $env:RAIJIN_TEST_LIST_TIMEOUT_MS='200'
 try{$r=Update $data $parent}finally{Remove-Item Env:RAIJIN_TEST_LIST_TIMEOUT_MS}
 Check 'a per-list timeout reports a deferred refresh' ($r.exit -eq 5 -and (Get-Content (Join-Path $f worker-note.txt) -Raw) -match 'update deferred: Cancelled') "exit=$($r.exit)"
 Set-Mode 'easylist' ''
 $cachePath=Join-Path $f public-rules.json
 $json=Get-Content $cachePath -Raw|ConvertFrom-Json
 function Set-RuleBytes($record,[string]$value,[string]$field) {
   $bytes=[Text.Encoding]::UTF8.GetBytes($value)
   $hash=[Security.Cryptography.SHA256]::Create()
   try{$record.Sha256=[BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','')}finally{$hash.Dispose()}
   $record.$field=[Convert]::ToBase64String($bytes)
 }
 $goodCache=[IO.File]::ReadAllText($cachePath)
 $badRules="! Raijin generic projection: 1`n||pagead2.googlesyndication.com^`n"+'||example.com/ordinary.js$script'+"`n"
 Set-RuleBytes $json $badRules Rules
 [IO.File]::WriteAllText($cachePath,($json|ConvertTo-Json -Compress))
 $r=Update $data $parent -Export;$ss=Snap $data
 Check 'export falls back to the verified bundled rules when the cached rules fail their canary' ($r.exit -eq 5 -and $ss.valid -and $ss.rules -ceq $seedText) "exit=$($r.exit)"
 $future=[DateTime]::UtcNow.AddDays(2).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00'
 [IO.File]::WriteAllText($cachePath,[regex]::Replace($goodCache,'"CheckedUtc":"[^"]+"','"CheckedUtc":"'+$future+'"'))
 $r=Update $data $parent -Export;$ss=Snap $data
 Check 'export keeps validated cached rules and repairs a future check time' ($r.exit -eq 0 -and $ss.checked -gt 0 -and $ss.checked -le [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() -and [IO.File]::ReadAllText($cachePath) -notmatch [regex]::Escape($future)) "exit=$($r.exit) checked=$($ss.checked)"
 $suppPath=Join-Path $f supplement-lists.json
 $supp=Get-Content $suppPath -Raw|ConvertFrom-Json
 $sparse=$supp.Lists|Where-Object Id -eq 'ubo-filters'
 Set-RuleBytes $sparse "[Adblock Plus 2.0]`n! Version: $($sparse.Version)`n$((Rules 'sparse' 5))`n" Data
 ($supp.Lists|Where-Object Id -eq 'peter-lowe').CheckedUtc=[DateTime]::UtcNow.AddDays(-31).ToString('yyyy-MM-ddTHH:mm:ss')+'+00:00'
 [IO.File]::WriteAllText($suppPath,($supp|ConvertTo-Json -Depth 6 -Compress))
 Set-Mode 'ubo-filters' '404';Set-Mode 'peter-lowe' '404';Make-Due $data
 $r=Update $data $parent;$ss=Snap $data
 Check 'a sparse backed-up supplement is dropped, an expired supplement reports partial success, and core rules still update' ($r.exit -eq 6 -and $ss.easy -eq [long]$refreshVersion -and $ss.rules.Contains('||peter-lowe-3.example^') -and !$ss.rules.Contains('||sparse-3.example^')) "exit=$($r.exit) easy=$($ss.easy)"
 $core=Join-Path $work core-only
 foreach($id in $ids | Select-Object -Skip 2){Set-Mode $id '404'}
 $r=Update $core $parent;Clear-Requests;$r2=Update $core $parent
 Check 'without any supplements a successful core refresh still observes the normal cadence' ($r.exit -eq 0 -and $r2.exit -eq 0 -and (Requests).Count -eq 0) "first=$($r.exit) next=$($r2.exit)"
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($x in $parents){if($x.p -and !$x.p.HasExited){Stop-NativeFixture $x.p $x.data;[void]$x.p.WaitForExit(10000)}}
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase;$state=[string]$server.State;Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $suppliedExe).Hash;failure=$failure;checks=$checks.ToArray();workerRuns=$samples.ToArray();serverState=$state;scope='Real maintenance worker processes against a loopback publisher stand-in and owned data folders; no real publisher is contacted and no personal profile is touched. The stand-in lists are synthetic; parity of the projection with the WPF code is checked separately (Test-PublisherParity.ps1).'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
