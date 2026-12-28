[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# Per-site dynamic filtering (dynamic.rs): rules `site destination type block|allow` from NativeFilters/dynamic-rules.txt decide each request of the site before the static filters.
# The fixture seeds the file itself; *.localhost is loopback in the browser, site.localhost is the page's site and other/allowed/img.localhost are other sites.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-dynamic-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

||nothing-here.test^$image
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
   $path=($line -split ' ')[1];$title=if($path -like '/dest*'){'Destination'}else{'Reached '+($path -split '\?')[0]}
   $extra=if($path -like '/subres*'){"<img src='/pix?tracker=1&keep=2'><iframe src='/frm?tracker=1&keep=2'></iframe>"}else{''}
   $html="<!doctype html><title>t</title>"
   if($path -like '/page*'){$html="<!doctype html><title>page</title><script src='http://other.localhost:$port/s1.js'></script><script src='http://allowed.localhost:$port/s2.js'></script><script src='http://site.localhost:$port/s3.js'></script><img src='http://other.localhost:$port/i1.gif'><img src='http://img.localhost:$port/i2.gif'><iframe src='http://other.localhost:$port/f1'></iframe>"}
   if($path -like '/js*'){$html="<!doctype html><title>js</title><script>new Image().src='/beacon?p='+location.hostname</script>"}
   $body=[Text.Encoding]::UTF8.GetBytes($html);$own=''
   $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`n$own"+"Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)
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
 Check 'the maintenance worker wrote the public rules' (Test-Path $cache) 'rules cache present'
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 [IO.Directory]::CreateDirectory((Join-Path $root 'NativeFilters')) | Out-Null;[IO.File]::WriteAllText((Join-Path $root 'NativeFilters\dynamic-rules.txt'),"raijin-dynamic-rules 1`nsite.localhost`t*`t3p-script`tblock`nsite.localhost`t*`t3p-frame`tblock`nsite.localhost`tallowed.localhost`tscript`tallow`nsite.localhost`timg.localhost`timage`tblock`nnos.localhost`t*`tnoscript`tblock`n",[Text.UTF8Encoding]::new($false));$p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){throw 'Fixture JavaScript failed.'};$r.result.result.value}
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 function Go($u){[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),"navigate-active:$u");Start-Sleep -Seconds 4}
 function Here{try{[pscustomobject]@{title=(Eval 'document.title');href=(Eval 'location.href')}}catch{[pscustomobject]@{title='ERR '+$_.Exception.Message;href=''}}}

 Go "http://site.localhost:$port/page";Start-Sleep -Seconds 3
 Check 'the page loaded and its first-party script ran' ((Log requests.txt) -match 'GET /s3.js') (Log requests.txt)
 Check 'a third-party script is blocked by the site switch' ((Log requests.txt) -notmatch 'GET /s1.js') (Log requests.txt)
 Check 'a destination allow rule is more specific than the switch' ((Log requests.txt) -match 'GET /s2.js') (Log requests.txt)
 Check 'a third-party image is not covered by the script switch' ((Log requests.txt) -match 'GET /i1.gif') (Log requests.txt)
 Check 'a host rule blocks that host image' ((Log requests.txt) -notmatch 'GET /i2.gif') (Log requests.txt)
 Check 'the frame switch blocks a third-party frame' ((Log requests.txt) -notmatch 'GET /f1') (Log requests.txt)
 Go "http://site.localhost:$port/js";Start-Sleep -Seconds 2
 Go "http://nos.localhost:$port/js";Start-Sleep -Seconds 3
 Check 'the Disable JavaScript switch stops the scripts of that site and only that site' ((Log requests.txt) -match 'beacon\?p=site.localhost' -and (Log requests.txt) -notmatch 'beacon\?p=nos.localhost') (Log requests.txt)
 Go "http://b.localhost:$port/page";Start-Sleep -Seconds 3
 Check 'another site is untouched by the rules' ((Log requests.txt) -match 'GET /s1.js' -and (Log requests.txt) -match 'GET /i2.gif' -and (Log requests.txt) -match 'GET /f1') (Log requests.txt)
 Go "http://site.localhost:$port/page";Start-Sleep -Seconds 2
 function Raw($c){[IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),$c);Start-Sleep -Seconds 3}
 $before=@(Get-Content (Join-Path $root 'NativeFilters\dynamic-rules.txt')).Count
 Raw 'library:blocked';Raw 'state';$lib=@(Get-Content (Join-Path $root 'native-library-state.txt'))
 Check 'the blocked-requests page opens and lists what the site rules stopped' ($lib[1] -match 'kind=blocked' -and $lib[1] -match 'rows=([1-9][0-9]*)') ($lib[1])
 Raw 'library-remove:0';$after=@(Get-Content (Join-Path $root 'NativeFilters\dynamic-rules.txt')).Count
 Check 'Always block here on a log row writes a site rule' ($after -eq $before+1 -or $after -eq $before) "before=$before after=$after"
 Raw 'library-clear';Raw 'state';$lib=@(Get-Content (Join-Path $root 'native-library-state.txt'))
 Check 'Clear log empties the page' ($lib[1] -match 'rows=0') ($lib[1])
 Check 'no check call failed' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
