[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-preferences-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$server=Start-Job -ArgumentList $port,$root -ScriptBlock {
 param($port,$root)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $root ready.txt),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$s.ReadTimeout=2000;$first=$s.ReadByte();if($first -eq 22){[IO.File]::AppendAllText((Join-Path $root tls.txt),"TLS`n");continue};if($first -lt 0){continue}
  $r=[IO.StreamReader]::new($s);$line=[char]$first+$r.ReadLine();while($r.ReadLine()){}
  [IO.File]::AppendAllText((Join-Path $root requests.txt),($line+"`n"))
  $body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned preferences fixture</title><h1>Local settings fixture</h1>')
  $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
  $s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$failure=$null;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Read-Log($file){if(Test-Path $file){Get-Content $file -Raw}else{''}}
function Stop-Browser{if($script:socket){$script:socket.Dispose();$script:socket=$null};if($script:p){Stop-NativeFixture $script:p $script:fixtureData;$script:p=$null}}
function Eval($js){$r=Cdp $script:socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true;awaitPromise=$true};if($r.error -or $r.result.exceptionDetails){throw 'Preference fixture evaluation failed.'};$r.result.result.value}
function State{[IO.File]::WriteAllText((Join-Path $script:fixtureData "native-commands-$($script:p.Id).txt"),'state');Start-Sleep -Milliseconds 500;Read-Log (Join-Path $script:fixtureData native-preferences-state.txt)}
function Launch([string]$directory,[switch]$Private){
 $script:fixtureData=$directory;$script:debug=Free-Port
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$script:debug --use-fake-device-for-media-stream --host-resolver-rules=`"MAP native-public.test 127.0.0.1`" --no-proxy-server"
 $mode=if($Private){@('--inprivate')}else{@()}
 $script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$directory+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$script:debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native preference target unavailable.'}
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 Check 'startup completes with explicit environment privacy options' ((Eval 'document.title') -eq 'New tab' -and (Read-Log (Join-Path $directory security-checks.txt)) -match 'environment-privacy-consumed=true') 'runtime queried SSO off, custom crash reporting and tracking prevention on'
}
function WaitLog($path,$pattern,[int]$seconds=20){$end=(Get-Date).AddSeconds($seconds);while((Get-Date) -lt $end -and (Read-Log $path) -notmatch $pattern){Start-Sleep -Milliseconds 200}} # a busy PC fetches later than any fixed wait
try{
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $root ready.txt));$i++){Start-Sleep -Milliseconds 250}
 Check 'owned settings fixture server ready' (Test-Path (Join-Path $root ready.txt)) 'loopback only; fake test media, no grants'
 $normal=Join-Path $root normal;[void][IO.Directory]::CreateDirectory($normal)
 $file=Join-Path $normal native-preferences.v1
 $config="RaijinNativePreferences=1`nsavePasswords=false`nautofill=false`nstrictTracking=true`nonlineReputation=true`nhttpsFirst=false`nquietNotifications=false`nremoveTracking=true`nblocked`tcamera`thttp://127.0.0.1:$port`n"
 [IO.File]::WriteAllText($file,$config,[Text.UTF8Encoding]::new($false));$hash=(Get-FileHash $file).Hash
 Launch $normal
 Check 'persisted normal profile preferences read back from real controller' ((Read-Log (Join-Path $normal profile-checks.txt)) -match 'private=false;profile=Default;passwords=false;autofill=false;tracking=3;reputation=true') 'no credential stores inspected'
 Check 'navigation and permission preferences loaded from disk' ((State) -match 'private=false;httpsFirst=false;quietNotifications=false;removeTracking=true;blockedRules=1') 'read-only owned fixture state'
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/permissions"});Start-Sleep -Seconds 1
 $result=Eval "navigator.mediaDevices.getUserMedia({video:true}).then(s=>{s.getTracks().forEach(t=>t.stop());return 'unexpected-grant'}).catch(e=>e.name)"
 Check 'saved camera block denies a real request before review' ($result -eq 'NotAllowedError' -and (Read-Log (Join-Path $normal security-checks.txt)) -match 'permission-saved-block=true') $result
 Check 'saved block still reads back permission non-persistence' ((Read-Log (Join-Path $normal security-checks.txt)) -match 'permission-not-persisted=true') 'Deny first; SavesInProfile=false'
 Add-Content -LiteralPath (Join-Path $normal open.txt) "http://127.0.0.1:$port/clean?utm_source=owned&keep=1#fragment";WaitLog (Join-Path $root requests.txt) 'GET /clean\?'
 Check 'host GET removes tracking parameters before network' ((Read-Log (Join-Path $root requests.txt)) -match 'GET /clean\?keep=1 ' -and (Read-Log (Join-Path $root requests.txt)) -notmatch '/clean\?utm_') 'owned actual listener'
 Add-Content -LiteralPath (Join-Path $normal open.txt) "http://native-public.test:$port/https-disabled";Start-Sleep -Seconds 2;WaitLog (Join-Path $normal security-checks.txt) 'public-http-cancel=true'
 Check 'HTTPS-first off still holds public HTTP without plaintext or TLS attempt' ((Read-Log (Join-Path $root requests.txt)) -notmatch '/https-disabled' -and !(Test-Path (Join-Path $root tls.txt)) -and (Read-Log (Join-Path $normal security-checks.txt)) -match 'public-http-cancel=true') 'warning and document request boundary remain on'
 Stop-Browser
 Launch $normal
 Check 'normal restart retains exact settings and blocks' ((State) -match 'blockedRules=1' -and (Read-Log (Join-Path $normal profile-checks.txt)) -match 'tracking=3;reputation=true') 'same owned saved file'
 Stop-Browser
 Check 'startup, requests and restart never rewrite saved preferences' ((Get-FileHash $file).Hash -eq $hash) 'settings mutate only on explicit normal Apply'
 $private=Join-Path $root private;[void][IO.Directory]::CreateDirectory($private)
 $privateFile=Join-Path $private native-preferences.v1
 $privateConfig=$config.Replace('savePasswords=false','savePasswords=true').Replace('autofill=false','autofill=true').Replace('strictTracking=true','strictTracking=false').Replace('onlineReputation=true','onlineReputation=false').Replace('removeTracking=true','removeTracking=false')
 [IO.File]::WriteAllText($privateFile,$privateConfig,[Text.UTF8Encoding]::new($false));$privateHash=(Get-FileHash $privateFile).Hash
 Launch $private -Private
 Check 'private guards override stored credential and tracking choices' ((Read-Log (Join-Path $private profile-checks.txt)) -match 'private=true;profile=RaijinPrivate;passwords=false;autofill=false;tracking=3;reputation=false') 'actual InPrivate mode and profile readbacks'
 Check 'private window reads blocked rules and navigation preferences' ((State) -match 'private=true;httpsFirst=false;quietNotifications=false;removeTracking=false;blockedRules=1') 'read-only normal snapshot'
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/private-permissions"});Start-Sleep -Seconds 1
 $privateResult=Eval "navigator.mediaDevices.getUserMedia({video:true}).then(s=>{s.getTracks().forEach(t=>t.stop());return 'unexpected-grant'}).catch(e=>e.name)"
 Check 'private controller enforces saved camera block before review' ($privateResult -eq 'NotAllowedError' -and (Read-Log (Join-Path $private security-checks.txt)) -match 'permission-saved-block=true') $privateResult
 Add-Content -LiteralPath (Join-Path $private open.txt) "http://127.0.0.1:$port/unclean?utm_source=owned&keep=1";WaitLog (Join-Path $root requests.txt) 'GET /unclean\?'
 Check 'tracking cleanup off preserves host URL query bytes' ((Read-Log (Join-Path $root requests.txt)) -match 'GET /unclean\?utm_source=owned&keep=1 ') 'owned actual listener'
 Stop-Browser
 Check 'private launch and exit leave saved preferences byte-identical' ((Get-FileHash $privateFile).Hash -eq $privateHash -and !(Test-Path (Join-Path $private native-preferences.lock))) 'private does not acquire a settings write lock'
 $empty=Join-Path $root private-empty;[void][IO.Directory]::CreateDirectory($empty);Launch $empty -Private;Stop-Browser
 Check 'private-only default launch creates no preferences file or lock' (!(Test-Path (Join-Path $empty native-preferences.v1)) -and !(Test-Path (Join-Path $empty native-preferences.lock))) 'no settings persistence from private mode'
 foreach($bad in @('malformed','version','oversize')){
  $directory=Join-Path $root $bad;[void][IO.Directory]::CreateDirectory($directory);$badFile=Join-Path $directory native-preferences.v1
  $bytes=switch($bad){'malformed'{[Text.Encoding]::UTF8.GetBytes('broken')};'version'{[Text.Encoding]::UTF8.GetBytes($config.Replace('Preferences=1','Preferences=2'))};'oversize'{New-Object byte[] (1MB+1)}}
  [IO.File]::WriteAllBytes($badFile,$bytes);$badHash=(Get-FileHash $badFile).Hash
  $badProcess=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$directory+'"'),'--test-open-file','--test-eager-home') -PassThru
  if(!$badProcess.WaitForExit(10000)){Stop-NativeFixture $badProcess $directory;throw 'Invalid preference startup did not refuse promptly.'}
  Check ($bad+' preferences refuse before browser/profile creation') ($badProcess.ExitCode -eq 2 -and !(Test-Path (Join-Path $directory WebView2)) -and (Get-FileHash $badFile).Hash -eq $badHash) 'original file retained; no automatic default/reset'
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old;Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;noWindowUi=$true;failure=$failure;checks=$checks.ToArray();scope='Owned prewritten native preference fixtures, real controller setting readbacks, real denied fake-media request, host GET query observations, normal restart/private read-only boundaries and invalid-file refusal. No Windows UI input, permission/capture grant, credential-store reads, personal profiles or installation. Actual settings dialog Apply/Cancel/keyboard/accessibility remains unverified; atomic persistence/private Apply/conflict behavior has separate Rust tests.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
