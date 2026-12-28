[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$checks=[Collections.Generic.List[object]]::new()
try{foreach($private in @($false,$true)){
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$debug=$l.LocalEndpoint.Port;$l.Stop()
 $root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-https-success-'+[guid]::NewGuid().ToString('N'))
 [void][IO.Directory]::CreateDirectory($root)
 $p=$null;$socket=$null
 try{
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"
  $mode=if($private){@('--inprivate')}else{@()}
  $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
  $ready=$false
  for($i=0;$i -lt 80 -and !$ready;$i++){Start-Sleep -Milliseconds 250;try{$ready=@((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object {$_.type -eq 'page' -and $_.title -eq 'New tab'}).Count -gt 0}catch{}}
  if(!$ready){throw 'Native startup unavailable.'}
  Add-Content -LiteralPath (Join-Path $root open.txt) 'http://example.com/'
  $target=$null
  for($i=0;$i -lt 100 -and !$target;$i++){Start-Sleep -Milliseconds 250;$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object {$_.type -eq 'page' -and $_.url -eq 'https://example.com/' -and $_.title -eq 'Example Domain'}|Select-Object -First 1}
  if(!$target){throw 'Live encrypted example.com document unavailable.'}
  $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
  # A DevTools target can publish its title before load completion, especially in a fresh private profile.
  for($readyAttempt=0;$readyAttempt -lt 60;$readyAttempt++){
   $r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression="location.protocol==='https:'&&document.title==='Example Domain'&&document.readyState==='complete'";returnByValue=$true}
   if($r.result.result.value -eq $true){break};Start-Sleep -Milliseconds 100
  }
  $checks.Add(@{name='host HTTP GET completes as real HTTPS document';inPrivate=$private;success=($r.result.result.value -eq $true)})
  [IO.File]::WriteAllText((Join-Path $root "native-commands-$($p.Id).txt"),'state');Start-Sleep -Milliseconds 500
  $state=Get-Content (Join-Path $root native-state.txt) -Raw
  $checks.Add(@{name='successful upgrade has no blocked fallback, pending attempt or exception';inPrivate=$private;success=($state -notmatch 'httpBlocked=true|httpUpgrade=true|httpExceptions=[1-9]')})
 }finally{if($socket){$socket.Dispose()};if($p){Stop-NativeFixture $p $root}}
}}finally{
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();scope='Owned signed-out disposable normal/private profiles. Host open.txt GET to http://example.com/ completed at real HTTPS Example Domain; default certificate validation, no intercepted response, resolver mapping or bypass flags. No general live-site/performance claim.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
if(@($checks|Where-Object {!$_.success}).Count -or $checks.Count -ne 4){throw 'HTTPS success checks failed.'}
$checks|Format-Table
