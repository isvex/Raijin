[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# `$urlskip` list rules: a top-level link that goes through a tracking hop is redirected straight to its destination, so the hop is never contacted.
# `$removeparam` list rules share the path: a top-level link carrying a tracking parameter is loaded without it (an `@@...$removeparam` exception leaves a page alone).
# Needs a fault-injection build (RAIJIN_TEST_LISTS_BASE feeds loopback lists through the real maintenance worker). The hop is 127.0.0.1 and the destination is
# localhost (both loopback, so the plain-HTTP warning stays out of the way); the fixture logs every request it receives.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-urlskip-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

||127.0.0.1^*/hop$doc,urlskip=?url
||127.0.0.1^*/b64$doc,urlskip=?u -base64
||127.0.0.1^*/rx/$doc,urlskip=/\/rx\/(.+)$/ -uricomponent
||127.0.0.1^*/rp$doc,removeparam=tracker
||127.0.0.1^*/rpx$doc,removeparam=tracker
@@||127.0.0.1^*/rpx$removeparam
||127.0.0.1^*/pix$image,removeparam=tracker
||127.0.0.1^*/frm$subdocument,removeparam=tracker
||127.0.0.1^*/xhr$xhr,removeparam=tracker
||127.0.0.1^*/xhr$xhr,removeparam=/^trk_/
||localhost^*/xhr$xhr,removeparam=tracker
||127.0.0.1^*/ut/$doc,uritransform=/\/ref=[^\/?#]+//
'@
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
   if($line -like 'OPTIONS*'){$pf=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 204 No Content`r`nAccess-Control-Allow-Origin: http://127.0.0.1:$port`r`nAccess-Control-Allow-Credentials: true`r`nAccess-Control-Allow-Headers: x-test`r`nAccess-Control-Max-Age: 0`r`nContent-Length: 0`r`nConnection: close`r`n`r`n");$s.Write($pf,0,$pf.Length);continue}
   $path=($line -split ' ')[1];$title=if($path -like '/dest*'){'Destination'}else{'Reached '+($path -split '\?')[0]}
   $extra=if($path -like '/subres*'){"<img src='/pix?tracker=1&keep=2'><iframe src='/frm?tracker=1&keep=2'></iframe><script>fetch('/xhr?tracker=1&trk_a=1&keep=2').then(r=>r.text()).then(t=>window.xs=t).catch(e=>window.xs='ERR '+e);fetch('http://localhost:$port/xhr?tracker=1&keep=2',{credentials:'include'}).then(r=>r.text()).then(t=>window.xc=t).catch(e=>window.xc='ERR '+e);fetch('http://localhost:$port/xhr?tracker=1&keep=3',{credentials:'include',headers:{'X-Test':'1'}}).then(r=>r.text()).then(t=>window.xp=t).catch(e=>window.xp='ERR '+e)</script>"}else{''}
   $cors=if($path -like '/xhr*'){"Access-Control-Allow-Origin: http://127.0.0.1:$port`r`nAccess-Control-Allow-Credentials: true`r`n"}else{''}
   $body=[Text.Encoding]::UTF8.GetBytes($(if($path -like '/xhr*'){'xhr-ok'}else{"<!doctype html><title>$title</title><h1>$title</h1>$extra"}))
   $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`n$cors"+"Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$failure=$null;$par=$null
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$oldBase=$env:RAIJIN_TEST_LISTS_BASE
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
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
 Check 'the ingested rules keep their urlskip rules' ($text.Contains('||127.0.0.1^*/hop$doc,urlskip=?url') -and $text.Contains('urlskip=/\/rx\/(.+)$/ -uricomponent') -and $text.Contains('removeparam=tracker') -and $text.Contains('$image,removeparam=tracker') -and $text.Contains('$xhr,removeparam=/^trk_/') -and $text.Contains('@@||127.0.0.1^*/rpx$removeparam')) 'urlskip rules present'
 Check 'the ingested rules keep the uritransform rule of a uBlock Origin list' ($text.Contains('||127.0.0.1^*/ut/$doc,uritransform=/\/ref=[^\/?#]+//')) 'uritransform'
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
 $dest="http://localhost:$port/dest"
 Go "http://127.0.0.1:$port/hop?url=$([uri]::EscapeDataString("${dest}?a=1"))";$w=Here
 Check 'a query-parameter hop goes straight to its destination' ($w.title -eq 'Destination' -and $w.href -eq "${dest}?a=1") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/b64?u=$([uri]::EscapeDataString([Convert]::ToBase64String([Text.Encoding]::ASCII.GetBytes("${dest}-b64"))))";$w=Here
 Check 'a base64 hop is decoded and skipped' ($w.title -eq 'Destination' -and $w.href -eq "${dest}-b64") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/rx/$([uri]::EscapeDataString("${dest}-rx"))";$w=Here
 Check 'a regex-extracted, URI-decoded hop is skipped' ($w.title -eq 'Destination' -and $w.href -eq "${dest}-rx") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/plain?url=$([uri]::EscapeDataString($dest))";$w=Here
 Check 'a link no rule matches loads normally (the page is reached)' ($w.title -eq 'Reached /plain') ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/rp?tracker=1&keep=2";$w=Here
 Check 'a removeparam rule strips the tracking parameter from a top-level link' ($w.title -eq 'Reached /rp' -and $w.href -eq "http://127.0.0.1:$port/rp?keep=2") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/rpx?tracker=1&keep=2";$w=Here
 Check 'an @@ removeparam exception leaves the page alone' ($w.title -eq 'Reached /rpx' -and $w.href -eq "http://127.0.0.1:$port/rpx?tracker=1&keep=2") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/rp?keep=2";$w=Here
 Check 'a link without the parameter loads untouched' ($w.title -eq 'Reached /rp' -and $w.href -eq "http://127.0.0.1:$port/rp?keep=2") ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/ut/item/ref=sr_1?keep=2";$w=Here
 Check 'a uritransform rule rewrites the path of a top-level link; the tracking address is never requested' ($w.title -eq 'Reached /ut/item' -and $w.href -eq "http://127.0.0.1:$port/ut/item?keep=2" -and (Log requests.txt) -notmatch 'GET /ut/item/ref=') ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/subres";Start-Sleep -Seconds 2
 Check 'removeparam strips the tracking parameter from an image and a subframe request the page makes' ((Log requests.txt) -match 'GET /pix\?keep=2' -and (Log requests.txt) -match 'GET /frm\?keep=2' -and (Log requests.txt) -notmatch 'GET /(pix|frm)\?tracker') (Log requests.txt)
 Check 'removeparam strips parameters (a plain name and a regex) from a same-origin fetch, which still resolves' ((Eval 'window.xs') -eq 'xhr-ok' -and (Log requests.txt) -match 'GET /xhr\?keep=2' -and (Log requests.txt) -notmatch 'GET /xhr\?tracker=1&trk_a' -and (Log requests.txt) -notmatch 'trk_a') (Log requests.txt)
 [void](Eval 'fetch("/xhr?trk_repeat=1&keep=42").then(r=>r.text()).then(t=>window.xr=t); true')
 Start-Sleep -Milliseconds 800
 Check 'the same regex rule rewrites a later request without affecting its other parameter' ((Eval 'window.xr') -eq 'xhr-ok' -and (Log requests.txt) -match 'GET /xhr\?keep=42' -and (Log requests.txt) -notmatch 'trk_repeat') (Log requests.txt)
 Check 'removeparam on a credentialed cross-origin fetch keeps it working (CORS passes on the redirect hop) and strips the parameter' ((Eval 'window.xc') -eq 'xhr-ok' -and (Log requests.txt) -notmatch 'GET /xhr\?tracker=1&keep=2') ((Eval 'window.xc')+' / '+(Log requests.txt))
 Check 'removeparam on a cross-origin fetch that needs a CORS preflight still resolves, with the parameter stripped' ((Eval 'window.xp') -eq 'xhr-ok' -and (Log requests.txt) -match 'GET /xhr\?keep=3' -and (Log requests.txt) -notmatch 'GET /xhr\?tracker=1&keep=3') ((Eval 'window.xp')+' / '+(Log requests.txt))
 Go "http://127.0.0.1:$port/hop?url=javascript%3Aalert(1)";$w=Here
 Check 'a non-http destination is never followed (the hop page loads instead)' ($w.title -eq 'Reached /hop') ($w|ConvertTo-Json -Compress)
 Check 'the skipped hops never reached the network, the others did' ((Log requests.txt) -notmatch 'GET /(hop\?url=http|b64|rx/)' -and (Log requests.txt) -notmatch 'GET /rp\?tracker' -and (Log requests.txt) -match 'GET /rp\?keep=2' -and (Log requests.txt) -match 'GET /rpx\?tracker=1' -and (Log requests.txt) -match 'GET /plain' -and (Log requests.txt) -match 'GET /hop\?url=javascript') (Log requests.txt)
 Check 'the shell cancelled and held each skipped hop' (@(([regex]::Matches((Log security-checks.txt),'urlskip-cancel=true'))).Count -ge 4 -and @(([regex]::Matches((Log security-checks.txt),'urlskip-hop-held=true'))).Count -ge 4) (Log security-checks.txt)
 Check 'every skipping call succeeded' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
