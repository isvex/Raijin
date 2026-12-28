[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# `$redirect=<resource>` list rules: the blocked request is answered locally with a harmless stand-in (blank script, 1x1 gif, ad-player stub, empty
# text) instead of failing, while unknown resources and plain rules still just block. Needs a fault-injection build (RAIJIN_TEST_LISTS_BASE feeds
# loopback lists through the real maintenance worker). `redirect-test.example` is mapped to the fixture server so a leaked request would be logged.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-redirect-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

||redirect-test.example^*/a.js$script,redirect=noopjs
||redirect-test.example^*/ima.js$script,redirect=google-ima.js
||redirect-test.example^*/p.gif$image,redirect=1x1.gif
||redirect-test.example^*/t.txt$xhr,redirect=nooptext
||redirect-test.example^*/u.js$script,redirect=no-such-resource
||redirect-test.example^*/plain.js$script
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
 $h="http://redirect-test.example:$port"
 $page="<!doctype html><title>Redirect fixture</title><body><script>window.r={}</script>"+
  "<script src=`"$h/a.js`" onload=`"r.js=1`" onerror=`"r.js=0`"></script>"+
  "<script src=`"$h/ima.js`" onload=`"r.ima=(typeof google!=='undefined'&&!!google.ima)?2:1`" onerror=`"r.ima=0`"></script>"+
  "<script src=`"$h/u.js`" onload=`"r.unknown=1`" onerror=`"r.unknown=0`"></script>"+
  "<script src=`"$h/plain.js`" onload=`"r.plain=1`" onerror=`"r.plain=0`"></script>"+
  "<img src=`"$h/p.gif`" onload=`"r.gif=[this.naturalWidth,this.naturalHeight]`" onerror=`"r.gif=0`"></body>"
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){}
   [IO.File]::AppendAllText((Join-Path $root requests.txt),($line+"`n"))
   $body=[Text.Encoding]::UTF8.GetBytes($page)
   $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)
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
 Check 'the ingested rules keep their redirect option' ($text.Contains('||redirect-test.example^*/a.js$script,redirect=noopjs')) 'redirect=noopjs present'
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --host-resolver-rules=`"MAP redirect-test.example 127.0.0.1`" --no-proxy-server"
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){throw 'Fixture JavaScript failed.'};$r.result.result.value}
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/page"});Start-Sleep -Seconds 4
 Check 'the fixture page loaded' ((Eval 'document.title') -eq 'Redirect fixture') (Eval 'document.title')
 $r=Eval 'JSON.stringify(window.r)' | ConvertFrom-Json
 Check 'a blank-script redirect loads as a script (onload fires)' ($r.js -eq 1) ($r|ConvertTo-Json -Compress)
 Check 'the ad-player redirect loads and defines the player API' ($r.ima -eq 2) ($r|ConvertTo-Json -Compress)
 Check 'the 1x1 image redirect decodes as a 1x1 image' ((@($r.gif) -join 'x') -eq '1x1') ($r|ConvertTo-Json -Compress)
 Check 'an unknown redirect resource still just blocks (onerror)' ($r.unknown -eq 0) ($r|ConvertTo-Json -Compress)
 Check 'a plain blocking rule still blocks (onerror)' ($r.plain -eq 0) ($r|ConvertTo-Json -Compress)
 [void](Eval "fetch('http://redirect-test.example:$port/t.txt').then(x=>x.text().then(t=>{window.__t=[x.status,x.headers.get('content-type'),t.length]}));true");Start-Sleep -Seconds 2
 $t=Eval 'JSON.stringify(window.__t)'|ConvertFrom-Json
 Check 'the text redirect answers a fetch with 200, text/plain and a one-byte body' ($t[0] -eq 200 -and $t[1] -like 'text/plain*' -and $t[2] -le 1) ($t -join ',')
 Check 'no redirected or blocked request reached the network' ((Log requests.txt) -notmatch '/(a|ima|u|plain)\.js|/p\.gif|/t\.txt') (Log requests.txt)
 Check 'the stand-ins were served by the shell' (@(([regex]::Matches((Log security-checks.txt),'redirect-resource-served=true'))).Count -ge 4) (Log security-checks.txt)
 Check 'every serving call succeeded' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
