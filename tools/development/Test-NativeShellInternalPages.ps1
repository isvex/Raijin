[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-pages-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$debug=Free-Port
$server=Start-Job -ArgumentList $port,$data -ScriptBlock{
 param($port,$data)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $data ready.txt),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$s.ReadTimeout=2000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};while($r.ReadLine()){}
 $body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned page retained</title><script>window.ownedMarker="original-document"</script><h1>Owned web page</h1>');$head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$failure=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Command($value){$path=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText(($path+'.tmp'),$value);Move-Item -LiteralPath ($path+'.tmp') -Destination $path -Force;for($attempt=0;$attempt -lt 100 -and (Test-Path $path);$attempt++){Start-Sleep -Milliseconds 100};if(Test-Path $path){throw "Native page command was not accepted: $value"};Start-Sleep -Milliseconds 200}
function Page-State{Command state;$map=@{};foreach($pair in ((Get-Content (Join-Path $data native-settings-state.txt) -Raw).Trim() -split ';')){$key,$value=$pair -split '=',2;$map[$key]=$value};$map}
function Tab-Count{@(Get-Content (Join-Path $data native-state.txt)|Where-Object {$_ -match '^tab='}).Count}
function Targets{@((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page)}
function Connect-Target($target){$script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0}
function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true};if($r.error -or $r.result.exceptionDetails){throw 'Owned page evaluation failed.'};$r.result.result.value}
try{
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $data ready.txt));$i++){Start-Sleep -Milliseconds 250}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug";$mode=if($InPrivate){@('--inprivate')}else{@()}
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $target=$null;for($i=0;$i -lt 80 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=Targets|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native target unavailable.'};Connect-Target $target
 for($i=0;$i -lt 60 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 [void](Cdp $socket ([ref]$id) Page.navigate @{url="http://127.0.0.1:$port/before"});Start-Sleep -Seconds 1
 Check 'owned web document loads before Settings' ((Eval 'ownedMarker') -eq 'original-document') 'actual WebView2 document'
 # Use an owned compact window so scrolling is exercised even when Appearance fits at desktop height.
 $p.Refresh();$window=$p.MainWindowHandle
 if($window -eq [IntPtr]::Zero -or ![W.U]::MoveWindow($window,24,24,960,520,$true)){throw 'Could not resize the owned Settings test window.'}
 $before=@(Targets).Count;Command settings;$page=Page-State
 Check 'Settings opens as its own native tab' ((Tab-Count) -eq 2 -and $page.visible -eq 'true' -and $page.coreNull -eq 'true') 'no content controller for native Settings'
 Check 'Settings creates no extra renderer page' (@(Targets).Count -eq $before) 'DevTools page-target count unchanged'
 Check 'Settings viewport fills current browsing width' ([int]$page.viewportWidth -eq [int]$page.rootWidth -and [int]$page.width -gt 0) ($page|ConvertTo-Json -Compress)
 Check 'all real controls fit full-width content without horizontal scrolling' ($page.controls -eq '117' -and $page.controlsFit -eq 'true' -and $page.horizontalScroll -eq 'false') ($page|ConvertTo-Json -Compress)
 Check 'native page has a bounded vertical scroll range' ([int]$page.content -gt [int]$page.height) ($page|ConvertTo-Json -Compress)
 Check 'web document remains intact behind Settings tab' ((Eval 'ownedMarker') -eq 'original-document') 'original controller/document retained'
 Command 'settings-scroll:2147483647';$bottom=Page-State
 Check 'scroll clamps to exact bottom' ([int]$bottom.offset -eq ([int]$bottom.content-[int]$bottom.height)) ($bottom|ConvertTo-Json -Compress)
 Command 'select:0';$hidden=Page-State
 Check 'switching to web tab hides native page without closing it' ($hidden.open -eq 'true' -and $hidden.visible -eq 'false' -and (Tab-Count) -eq 2) 'same Settings tab/draft retained'
 Command settings;$reopened=Page-State
 Check 'opening Settings again reuses same tab and scroll position' ((Tab-Count) -eq 2 -and $reopened.tab -eq $page.tab -and $reopened.offset -eq $bottom.offset) 'no duplicate page or discarded draft'
 Command 'settings-scroll:-2147483648';$top=Page-State
 Check 'scroll clamps at top' ($top.offset -eq '0') ($top|ConvertTo-Json -Compress)
 Command close-settings;$closed=Page-State
 Check 'closing native Settings returns to existing web tab' ($closed.open -eq 'false' -and (Tab-Count) -eq 1 -and (Eval 'ownedMarker') -eq 'original-document') 'no reload or replacement of existing document'
 Check 'native page close restores the actual selected document caption' ($closed.titleCurrent -eq 'true') 'window caption agrees with current native tab model'
 for($cycle=0;$cycle -lt 10;$cycle++){Command settings;Command close-settings};$afterCycles=Page-State
 Check 'repeated native pages release GDI and USER objects' ([int]$afterCycles.gdi -le [int]$closed.gdi+2 -and [int]$afterCycles.user -le [int]$closed.user+2) (@{beforeGdi=$closed.gdi;afterGdi=$afterCycles.gdi;beforeUser=$closed.user;afterUser=$afterCycles.user}|ConvertTo-Json -Compress)
 Check 'repeated native pages retain one web controller and original document' (@(Targets).Count -eq $before -and (Eval 'ownedMarker') -eq 'original-document') 'ten real open/close cycles'
 Command settings;Command ("navigate-active:http://127.0.0.1:$port/after");Start-Sleep -Seconds 2
 $converted=Page-State;$newTarget=Targets|Where-Object url -like '*/after'|Select-Object -First 1
 Check 'address navigation converts Settings tab to a normal protected controller' ($converted.open -eq 'false' -and (Tab-Count) -eq 2 -and $null -ne $newTarget) 'host navigation and all normal registration/profile guards'
 $socket.Dispose();Connect-Target $newTarget
 Check 'converted tab loads the actual owned web document' ((Eval 'ownedMarker') -eq 'original-document') 'real HTTP fixture response'
 $record=Get-Content (Join-Path $data profile-checks.txt) -Raw;$expected=if($InPrivate){'private=true;profile=RaijinPrivate;passwords=false;autofill=false;tracking=3'}else{'private=false;profile=Default;passwords=true;autofill=true;tracking=2'}
 Check 'converted controller retains correct normal/private profile guards' ($record -match $expected) 'actual profile/settings readbacks'
 Check 'viewing/closing Settings writes no preference file or lock' (!(Test-Path (Join-Path $data native-preferences.v1)) -and !(Test-Path (Join-Path $data native-preferences.lock))) 'no Apply or permission decisions exercised'
 $security=Get-Content (Join-Path $data security-checks.txt) -Raw
 Check 'all mandatory environment/controller boundaries succeed' ($security -notmatch '=false' -and $security -match 'document-request-boundaries=true') 'same production security initialization'
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()};if($p){Stop-NativeFixture $p $data};$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old;Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;noWindowUi=$true;failure=$failure;checks=$checks.ToArray();scope='Owned real native controls and WebView2 documents; production Settings entry/close/navigation via opt-in fixture channel, read-only geometry, bounded scroll and target counts. Owned window resize only. No global input, privacy-setting change, Apply, permission/capture grant or foreground bypass. Actual keyboard/accessibility/readability need separate UI observation.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
