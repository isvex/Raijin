[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ListsDirectory,[switch]$InPrivate)
# `$csp` list rules: a document (a page, or a frame inside another site's page) whose host a rule names gets the rule's Content-Security-Policy added, so the script it would run is blocked;
# an `@@...$csp` exception cancels the policy, a page no rule names is never touched. Needs a fault-injection build (RAIJIN_TEST_LISTS_BASE feeds loopback lists through the real maintenance worker).
# The fixture pages beacon (`/beacon?...`) when their script runs; every request is logged.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-csp-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$listPort=Free-Port;$debug=Free-Port
$lists=Join-Path $root lists;[void][IO.Directory]::CreateDirectory($lists)
foreach($f in Get-ChildItem $ListsDirectory -Filter *.txt){Copy-Item $f.FullName (Join-Path $lists $f.Name)}
$rules=@'

||127.0.0.1^*/cspdoc$csp=script-src 'none'
||127.0.0.1^*/cspframe$csp=script-src 'none'
||127.0.0.1^*/cspexc$csp=script-src 'none'
@@||127.0.0.1^*/cspexc$csp
||127.0.0.1^*/cspown$csp=script-src 'none'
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
   $own=''
   if($path -like '/csptop*'){$html="<!doctype html><title>top</title><iframe src='http://127.0.0.1:$port/cspframe'></iframe><iframe src='http://127.0.0.1:$port/cspctlframe'></iframe>"}
   elseif($path -like '/csp*'){$html="<!doctype html><title>start</title><script>document.title='ran';new Image().src='/beacon?p='+location.pathname</script>";if($path -like '/cspown*'){$own="Content-Security-Policy: img-src *`r`n"}}
   else{$html="<!doctype html><title>$title</title><h1>$title</h1>$extra"}
   $body=[Text.Encoding]::UTF8.GetBytes($html)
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
 Check 'the ingested rules keep their csp rules and exception' ($text.Contains("||127.0.0.1^*/cspdoc`$csp=script-src 'none'") -and $text.Contains('@@||127.0.0.1^*/cspexc$csp')) 'csp rules present'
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

 function Beaconed($p){(Log requests.txt) -match ('GET /beacon\?p='+[regex]::Escape($p))}
 Go "http://127.0.0.1:$port/cspctl";Start-Sleep -Seconds 1;$w=Here
 Check 'a page no csp rule names runs its script (control)' ($w.title -eq 'ran' -and (Beaconed '/cspctl')) ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/cspdoc";Start-Sleep -Seconds 1;$w=Here
 Check 'a csp rule blocks the page script of the document it names' ($w.title -eq 'start' -and -not (Beaconed '/cspdoc')) ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/cspexc";Start-Sleep -Seconds 1;$w=Here
 Check 'an @@ csp exception cancels the policy' ($w.title -eq 'ran' -and (Beaconed '/cspexc')) ($w|ConvertTo-Json -Compress)
 Go "http://127.0.0.1:$port/cspown";Start-Sleep -Seconds 1;$w=Here
 Check 'the policy is added next to the page own Content-Security-Policy header' ($w.title -eq 'start' -and -not (Beaconed '/cspown')) ($w|ConvertTo-Json -Compress)
 Go "http://localhost:$port/csptop";Start-Sleep -Seconds 2
 Check 'a csp rule applies to a frame of another site, and not to its sibling frame' ((Beaconed '/cspctlframe') -and -not (Beaconed '/cspframe')) (Log requests.txt)
 Go "http://127.0.0.1:$port/cspctl";Start-Sleep -Seconds 1;$w=Here
 Check 'a normal page still loads after the policy documents' ($w.title -eq 'ran') ($w|ConvertTo-Json -Compress)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()}
 foreach($proc in @($par,$p)){if($proc -and !$proc.HasExited){Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;$env:RAIJIN_TEST_LISTS_BASE=$oldBase
 Stop-Job $server,$listServer;Remove-Job $server,$listServer
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback lists and fixture, real maintenance worker; no external traffic.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
