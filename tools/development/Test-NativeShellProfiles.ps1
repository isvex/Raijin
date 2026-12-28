[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$LegacyPrivateFlag,[switch]$NoWindowUi)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-profiles-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$profile=Join-Path $root data
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock {
 param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){
  if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);[void]$r.ReadLine();while($r.ReadLine()){}
   $b=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned profile fixture</title><main id=fixture>Profile isolation</main>')
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n")
   $s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
  }catch{
   # Chromium may preconnect without sending HTTP. An idle socket must not kill
   # the fixture server while another normal/private window is still using it.
  }finally{$c.Dispose()}
 }}finally{$l.Stop()}
}
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$checks=[Collections.Generic.List[object]]::new();$states=[Collections.Generic.List[object]]::new()
$p=$null;$socket=$null;$id=0
$privateFlag=if($LegacyPrivateFlag){'--private'}else{'--inprivate'}
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Eval($js){$r=Cdp $socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){$script:lastEvaluationError=$r;throw ('Profile fixture script failed: '+($r|ConvertTo-Json -Depth 6 -Compress))};$r.result.result.value}
function Wait-Title($title){
 for($attempt=0;$attempt -lt 60;$attempt++){
  try{if((Eval 'document.title') -eq $title){return}}catch{if($_.Exception.Message -notmatch 'Execution context|Cannot find context|Cannot find default execution context'){throw}}
  Start-Sleep -Milliseconds 250
 }
 throw "Document not ready: $title"
}
function Stop-Browser {
 if($script:socket){$script:socket.Dispose();$script:socket=$null}
 if($script:p -and !$script:p.HasExited){if($NoWindowUi){Stop-NativeFixture $script:p $profile}else{[void]$script:p.CloseMainWindow()};if(!$script:p.WaitForExit(10000)){foreach($child in (Tree $script:p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 $script:p=$null;Start-Sleep -Seconds 3
}
function Launch-Browser([bool]$private,[string[]]$extra=@()){
 Remove-Item (Join-Path $profile native-session.v1) -ErrorAction SilentlyContinue # Ordinary session restore would reopen the previous page; each launch here starts from a new tab
 $debug=Free-Port
 $script:debugPort=$debug
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"
 $mode=if($private){@($privateFlag)}else{@()}
 $script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$profile+'"'),'--test-open-file','--test-eager-home')+$mode+$extra) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native controller unavailable.'}
 $script:normalTargetId=$target.id
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 Wait-Title 'New tab'
 Check 'initial document ready' ((Eval 'document.title') -eq 'New tab') 'startup protection registered'
 $line=Get-Content (Join-Path $profile profile-checks.txt) -Tail 1
 $state=@{};foreach($field in $line.Split(';')){$pair=$field.Split('=',2);$state[$pair[0]]=$pair[1]}
 $states.Add($state)
 Check 'genuine runtime profile mode matches request' ($state.private -eq $private.ToString()) $state.private
 Check 'profile name matches request' ($state.profile -eq $(if($private){'RaijinPrivate'}else{'Default'})) $state.profile
 $script:p.Refresh()
 Check 'private window indicator matches mode' ($script:p.MainWindowTitle.EndsWith(' Private') -eq $private) 'window title'
 [void](Cdp $script:socket ([ref]$script:id) Page.navigate @{url="http://127.0.0.1:$port/fixture"})
 Wait-Title 'Owned profile fixture'
 Check 'owned profile fixture loaded' ((Eval 'document.title') -eq 'Owned profile fixture') 'loopback'
 $state
}
try{
 Start-Sleep -Seconds 2
 $idleClient=[Net.Sockets.TcpClient]::new();$idleClient.Connect([Net.IPAddress]::Loopback,$port)
 Start-Sleep -Seconds 4;$idleClient.Dispose()
 $probe=Invoke-WebRequest -UseBasicParsing "http://127.0.0.1:$port/server-probe" -TimeoutSec 5
 Check 'fixture survives idle browser preconnection' ($probe.StatusCode -eq 200 -and $server.State -eq 'Running') 'request read timeout is isolated to that connection'
 $state=Launch-Browser $false
 Check 'normal credential defaults enabled' ($state.passwords -eq 'true' -and $state.autofill -eq 'true') 'native WebView2 preferences only'
 Check 'normal tracking Balanced and online reputation opt-in' ($state.tracking -eq '2' -and $state.reputation -eq 'false') 'WPF defaults'
 [void](Eval "localStorage.setItem('owned-marker','normal');document.cookie='owned_cookie=normal; Max-Age=3600; SameSite=Lax; path=/'")
 Stop-Browser
 $state=Launch-Browser $true
 Check 'private credentials forced off' ($state.passwords -eq 'false' -and $state.autofill -eq 'false') 'host and genuine-profile guards'
 Check 'private tracking Strict' ($state.tracking -eq '3') 'WPF private default'
 Check 'private cannot see normal localStorage' (Eval "localStorage.getItem('owned-marker')===null") 'owned marker only'
 Check 'private cannot see normal cookie' (Eval "!document.cookie.includes('owned_cookie=normal')") 'owned cookie only'
 [void](Eval "localStorage.setItem('owned-marker','private');document.cookie='owned_cookie=private; Max-Age=3600; SameSite=Lax; path=/'")
 # A second tab must also use the genuine private profile and share this private session.
 $socket.Dispose();$script:socket=$null
 Add-Content -LiteralPath (Join-Path $profile open.txt) "http://127.0.0.1:$port/second"
 Start-Sleep -Seconds 2
 $debugArg=(Get-CimInstance Win32_Process|Where-Object {$_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine.Contains($profile) -and $_.CommandLine -match '--remote-debugging-port=(\d+)'}|Select-Object -First 1).CommandLine
 $debug=[regex]::Match($debugArg,'--remote-debugging-port=(\d+)').Groups[1].Value
 $target=(Invoke-RestMethod "http://127.0.0.1:$debug/json")|Where-Object {$_.type -eq 'page' -and $_.url -like '*/second'}|Select-Object -First 1
 if(!$target){throw 'Second private controller missing.'}
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 Check 'private tab shares private session storage' (Eval "localStorage.getItem('owned-marker')==='private'") 'second private controller'
 $line=Get-Content (Join-Path $profile profile-checks.txt) -Tail 1
 Check 'second tab verifies genuine private credential guards' ($line -match 'private=true;profile=RaijinPrivate;passwords=false;autofill=false') $line
 Stop-Browser
 $state=Launch-Browser $false
 Check 'normal localStorage survives private session unchanged' (Eval "localStorage.getItem('owned-marker')==='normal'") 'normal marker'
 Check 'normal cookie survives private session unchanged' (Eval "document.cookie.includes('owned_cookie=normal')&&!document.cookie.includes('owned_cookie=private')") 'normal cookie'
 Stop-Browser
 $state=Launch-Browser $true
 Check 'private localStorage absent after last private window closes' (Eval "localStorage.getItem('owned-marker')===null") 'new private session'
 Check 'private cookie absent after last private window closes' (Eval "!document.cookie.includes('owned_cookie=')") 'new private session'
 Stop-Browser
 $state=Launch-Browser $false @('--disable-password-saving','--disable-autofill','--strict-tracking','--online-reputation')
 Check 'explicit normal credential preferences honored' ($state.passwords -eq 'false' -and $state.autofill -eq 'false') 'both disabled'
 Check 'explicit normal tracking/reputation preferences honored' ($state.tracking -eq '3' -and $state.reputation -eq 'true') 'opt-in through native development flags'
 Stop-Browser
 $state=Launch-Browser $false
 $normalProcess=$script:p;$normalSocket=$script:socket;$normalCdpId=$script:id;$normalTarget=$script:normalTargetId
 try{
  for($session=1;$session -le 2;$session++){
   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$script:debugPort"
   $script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$profile+'"'),$privateFlag,'--test-open-file','--test-eager-home') -PassThru
   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
   $target=$null
   for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;$target=(Invoke-RestMethod "http://127.0.0.1:$script:debugPort/json")|Where-Object {$_.type -eq 'page' -and $_.id -ne $normalTarget}|Select-Object -First 1}
   if(!$target){throw 'Concurrent private controller unavailable.'}
   $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
   Wait-Title 'New tab'
   [void](Cdp $script:socket ([ref]$script:id) Page.navigate @{url="http://127.0.0.1:$port/concurrent"})
   Wait-Title 'Owned profile fixture'
   Check "private session $session isolated while normal stays open" (Eval "localStorage.getItem('owned-marker')===null&&!document.cookie.includes('owned_cookie=')") 'no normal or earlier private-session markers'
   [void](Eval "localStorage.setItem('owned-marker','concurrent-private');document.cookie='owned_cookie=private; Max-Age=3600; SameSite=Lax; path=/'")
   Stop-Browser
  }
 }finally{
  Stop-Browser;$script:p=$normalProcess;$script:socket=$normalSocket;$script:id=$normalCdpId
 }
 Check 'open normal window retains normal storage' (Eval "localStorage.getItem('owned-marker')==='normal'&&document.cookie.includes('owned_cookie=normal')") 'normal controller stayed alive throughout'
}finally{
 Stop-Browser;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $serverState=[string]$server.State;$serverErrors=@($server.ChildJobs|ForEach-Object {$_.Error|ForEach-Object ToString})
 Stop-Job $server;Remove-Job $server
 @{schema=1;noWindowUi=[bool]$NoWindowUi;nativeSha256=(Get-FileHash $NativeExe).Hash;privateLaunchFlag=$privateFlag;fixtureServerState=$serverState;fixtureErrors=$serverErrors;checks=$checks.ToArray();lastEvaluationError=$script:lastEvaluationError;profileReadbacks=$states.ToArray();scope='Same owned data root/loopback origin, normal/private restarts, second private tab, private-session restart while normal stays alive. Only fixture cookie/localStorage markers queried. Genuine profile/settings readbacks, not physical credential/passkey or all settings UI qualification. No personal profiles or installation used.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
