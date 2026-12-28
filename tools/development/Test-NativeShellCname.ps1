[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# CNAME uncloaking: a request to a subdomain of the page's own site whose canonical name the filters block is blocked too (cname.rs). The fixture answers the lookup through the test seam
# RAIJIN_TEST_CNAME (fault-injection builds), so no DNS is involved: metrics.site.localhost is declared a CNAME of collect.tracker.test, which a list rule blocks. *.localhost is loopback in the browser.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-cname-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

||collect.tracker.test^$image
@@||exempt.localhost^$cname
||standin.localhost^$script
||site.localhost^*strict.js$script,1p,strict1p
||standin.localhost^*s.js$script,redirect-rule=noop.js
@@||standin.localhost^*s.js$script,redirect-rule=noop.js,domain=exempt.localhost
html.localhost##^script[src*="adshield"]
html.localhost##^script[data-cfasync]:has-text(popundersPerIP)
'@
Add-Content -LiteralPath (Join-Path $lists 'ubo-filters.txt') -Value $rules -Encoding utf8
foreach($id in 'urlhaus','ubo-quickfixes'){if(!(Test-Path (Join-Path $lists "$id.txt"))){[IO.File]::WriteAllText((Join-Path $lists "$id.txt"),((1..700|ForEach-Object{"||$id-pad-$_.example"+'^'}) -join "`n"),[Text.UTF8Encoding]::new($false))}}
# The cookie list's included half is fetched beside it (publisher::include_url).
[IO.File]::WriteAllText((Join-Path $lists 'easylist-cookie-include.txt'),"! test include`n",[Text.UTF8Encoding]::new($false))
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
   # A blocked script reports whether it got the stand-in (onload: a blank script) or failed (onerror).
   $probe="<script src='http://standin.localhost:$port/s.js' onload=""document.title='stand-in'"" onerror=""document.title='blocked'""></script>"
   if($path -like '/page*'){$html="<!doctype html><title>page</title><script src='http://site.localhost:$port/strict.js?same=1'></script><script src='http://cdn.site.localhost:$port/strict.js?cdn=1'></script><img src='http://metrics.site.localhost:$port/px?c=1'><img src='http://cdn.site.localhost:$port/ok?c=1'><img src='http://other.localhost:$port/ok2?c=1'>$probe"}
   # uBO HTML filters: both scripts must be gone before they run; the last script reports which ran.
   if($path -like '/html*'){$html="<!doctype html><title>html</title><script src='/adshield.js'></script><script data-cfasync='false'>window.__p=1;/*popundersPerIP*/</script><script data-cfasync='false'>window.__k=1</script><script>document.title=((window.__a?'adshield':'')+(window.__p?'popunder':'')+(window.__k?'':'nokeep'))||'clean'</script>"}
   if($path -like '/adshield*'){$html='window.__a=1'}
   if($path -like '/exempt*'){$html="<!doctype html><title>exempt</title><img src='http://metrics.exempt.localhost:$port/px2?c=1'>$probe"}
   $body=[Text.Encoding]::UTF8.GetBytes($html);$own=''
   $ct=if($path -like '/adshield*'){'text/javascript'}else{'text/html; charset=utf-8'};$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $ct`r`n$own"+"Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)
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
 Check 'the ingested rules keep the tracker rule' ($text.Contains('||collect.tracker.test^$image')) 'rule present'
 Check 'the cname and stand-in exceptions are marked lines, not engine exceptions' ($text.Contains('! raijin cname exception: exempt.localhost') -and $text.Contains('! raijin stand-in exception: ||standin.localhost^*s.js$script,domain=exempt.localhost') -and !$text.Contains('@@||standin.localhost')) 'marked'
 Check 'an HTML filter is a marked line, not an engine rule' (([regex]::Matches($text,'! raijin html: html\.localhost##\^').Count -eq 2) -and ([regex]::Matches($text,'html\.localhost##\^').Count -eq 2)) 'marked'
 $env:RAIJIN_TEST_LISTS_BASE=$oldBase
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 $env:RAIJIN_TEST_CNAME='metrics.site.localhost=collect.tracker.test,metrics.exempt.localhost=collect.tracker.test';$p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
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
 Check 'the page loaded and its ordinary same-site subdomain image was requested' ((Log requests.txt) -match 'GET /ok\?c=1') (Log requests.txt)
 Check 'a different site is untouched' ((Log requests.txt) -match 'GET /ok2\?c=1') (Log requests.txt)
 Check 'a subdomain whose canonical name is blocked is blocked before it reaches the network' ((Log requests.txt) -notmatch 'GET /px') (Log requests.txt)
 Check 'the shell recorded the uncloaked block' ((Log security-checks.txt) -match 'cname-uncloaked-blocked=true') (Log security-checks.txt)
 Check 'a strict1p rule blocks a script from the page''s own host' ((Log requests.txt) -notmatch 'GET /strict\.js\?same=1') (Log requests.txt)
 Check 'the strict1p rule leaves another host of the same site alone' ((Log requests.txt) -match 'GET /strict\.js\?cdn=1') (Log requests.txt)
 Check 'a blocked script with a redirect-rule gets its stand-in' ((Here).title -eq 'stand-in') (Here).title
 Go "http://exempt.localhost:$port/exempt";Start-Sleep -Seconds 3
 Check 'a site with a $cname exception is not uncloaked' ((Log requests.txt) -match 'GET /px2\?c=1') (Log requests.txt)
 Check 'a stand-in exception keeps the script blocked without the stand-in' ((Here).title -eq 'blocked') (Here).title
 Go "http://html.localhost:$port/html";Start-Sleep -Seconds 2
 Check 'HTML filters remove a matching external and inline script before they run, and keep the others' ((Here).title -eq 'clean') (Here).title
 Check 'the blocked script never reached the network' ((Log requests.txt) -notmatch 'GET /s\.js') (Log requests.txt)
 Check 'no check call failed' ((Log security-checks.txt) -notmatch '=false') (Log security-checks.txt)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
