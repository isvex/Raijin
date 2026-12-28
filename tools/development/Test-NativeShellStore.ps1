[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-store-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($work)
& (Join-Path $PSScriptRoot New-NativeCrxTestFixtures.ps1) -OutputDirectory (Join-Path $work packages) -Installable
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
function Mode($package,$behavior='ok'){@{package=$package;behavior=$behavior}|ConvertTo-Json|Set-Content (Join-Path $work mode.json)}
Mode rsa2048
$server=Start-Job -ArgumentList $port,$work -ScriptBlock {
 param($port,$work)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};while($r.ReadLine()){};$path=($request -split ' ')[1].Split('?')[0]
  $mode=Get-Content (Join-Path $work mode.json) -Raw|ConvertFrom-Json;$meta=Get-Content (Join-Path $work ('packages/'+$mode.package+'.json')) -Raw|ConvertFrom-Json
  [IO.File]::AppendAllText((Join-Path $work requests.txt),($path+"`n"));$extra='';$status='200 OK'
  if($path -eq '/page'){$body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Page</title>owned page')}
  elseif($path -eq '/edge'){$digest=if($mode.behavior -eq 'digest'){'00'*32}else{$meta.sha256};$body=[Text.Encoding]::UTF8.GetBytes("<gupdate><app appid=`"$($meta.id)`" status=`"ok`"><updatecheck codebase=`"http://127.0.0.1:$port/package`" hash_sha256=`"$digest`" size=`"$($meta.size)`" version=`"1.0`" status=`"ok`"/></app></gupdate>")}
  else{
   if($mode.behavior -eq 'delay'){[IO.File]::WriteAllText((Join-Path $work delayed),'1');Start-Sleep -Seconds 4}
   $body=[IO.File]::ReadAllBytes((Join-Path $work ('packages/'+$mode.package+'.crx')))
   if($mode.behavior -eq 'tamper'){$body[$body.Length-1]=$body[$body.Length-1] -bxor 1}
   if($mode.behavior -like 'redirect*'){$status='302 Found';$location=if($mode.behavior -eq 'redirect-foreign'){'https://example.invalid/package'}else{"http://127.0.0.1:$port/loop"};$extra="Location: $location`r`n";$body=[byte[]]@()}
  }
  $contentType=if($path -eq '/page'){'text/html'}else{'application/octet-stream'};$header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Length: $($body.Length)`r`nContent-Type: $contentType`r`n${extra}Connection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$old=$env:RAIJIN_TEST_STORE_BASE
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 80 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command timeout: $v"};Start-Sleep -Milliseconds 200}
function State{Cmd state;Get-Content (Join-Path $data native-extensions-state.txt) -Raw}
function Wait-State($pattern){for($i=0;$i -lt 60;$i++){$s=State;if($s -match $pattern){return $s};Start-Sleep -Milliseconds 100};throw "State timeout: $pattern ($s)"}
function Install($package,$provider,$behavior='ok'){
 Mode $package $behavior;$meta=Get-Content (Join-Path $work ('packages/'+$package+'.json')) -Raw|ConvertFrom-Json
 Cmd ('store-install:'+$meta.id+':'+$provider);$meta
}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 $data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data);$env:RAIJIN_TEST_STORE_BASE="http://127.0.0.1:$port"
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:RAIJIN_TEST_STORE_BASE=$old
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 250}
 Cmd ext-list;[void](Wait-State 'builtin-ignored|bundled=true');Start-Sleep 1
 $rsa=Install rsa2048 chrome;$s=Wait-State ('ext='+$rsa.id+';enabled=true;bundled=false;source=chrome;')
 Check 'signed Chrome ZIP installs under developer ID with Store provenance' ($s -match ('ext='+$rsa.id+';enabled=true;bundled=false;source=chrome;')) 'real engine registration'
 Cmd "navigate-active:http://127.0.0.1:$port/page";Start-Sleep 3;Cmd state;$tools=Get-Content (Join-Path $data native-tools-state.txt) -Raw
 Check 'installed signed content script runs on owned page' ($tools.Contains('STORE Page')) 'actual page title changed'
 $ec=Install p256 edge;$s=Wait-State ('ext='+$ec.id+';enabled=true;bundled=false;source=edge;')
 Check 'signed P256 Edge ZIP installs after feed size/digest checks' ($s.Contains('source=edge;')) 'real engine registration'
 foreach($case in @(@('wrong-id','chrome','ok'),@('rsa1024','chrome','ok'),@('rsa2048','chrome','tamper'),@('p256','edge','digest'),@('rsa2048','chrome','redirect'),@('rsa2048','chrome','redirect-foreign'))){
  $package,$provider,$behavior=$case;[void](Install $package $provider $behavior);$s=Wait-State 'status=Store install unavailable:'
  Check ("refuses $package/$provider/$behavior") ($s -match 'status=Store install unavailable:') ($s.Split("`n")[0])
 }
 [void](Install rsa2048 chrome delay)
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work delayed));$i++){Start-Sleep -Milliseconds 100}
 Check 'delayed download actually started' (Test-Path (Join-Path $work delayed)) 'server receipt'
 Cmd 'navigate-active:about:blank';$s=Wait-State 'status=Store install canceled:'
 Check 'navigation during download cancels registration' ($s -match 'status=Store install canceled:') ($s.Split("`n")[0])
 Check 'finished success/refusal/cancellation leaves no staging directories' (@(Get-ChildItem (Join-Path $data Extensions) -Directory -Filter 'stage-*').Count -eq 0) 'owned extension storage'
 [IO.File]::WriteAllText((Join-Path $work delayed),'')
 [void](Install rsa2048 chrome delay)
 for($i=0;$i -lt 60 -and (Get-Content (Join-Path $work delayed) -Raw) -ne '1';$i++){Start-Sleep -Milliseconds 100}
 Check 'shutdown scenario has an in-flight Store download' ((Get-Content (Join-Path $work delayed) -Raw) -eq '1') 'server receipt'
 [IO.File]::WriteAllText((Join-Path $data ("native-commands-"+$p.Id+".txt")),'exit')
 $graceful=$p.WaitForExit(5000)
 Check 'closing during Store download exits the owned host' $graceful 'normal exit command; no force-stop fallback used for this assertion'
 $p=$null;Start-Sleep -Milliseconds 4500
 Check 'download-time close leaves no staged package' (@(Get-ChildItem (Join-Path $data Extensions) -Directory -Filter 'stage-*').Count -eq 0) 'does not qualify termination during extraction'
 $before=@(Get-Content (Join-Path $work requests.txt)).Count
 $data=Join-Path $work private;[void][IO.Directory]::CreateDirectory($data)
 $env:RAIJIN_TEST_STORE_BASE="http://127.0.0.1:$port"
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--private') -PassThru;$env:RAIJIN_TEST_STORE_BASE=$old
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 250}
 Cmd ('store-install:'+$rsa.id+':chrome');$s=State
 Check 'private Store install refuses before any request or staging' ($s.Contains('only in a normal Raijin window') -and @(Get-Content (Join-Path $work requests.txt)).Count -eq $before -and !(Test-Path (Join-Path $data Extensions))) 'private guard and server request log'
}catch{$failure=$_.Exception.Message;throw}finally{
 $env:RAIJIN_TEST_STORE_BASE=$old;if($p){Stop-NativeFixture $p $data};Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Disposable in-memory test keys and signed installable ZIPs; loopback Store transport with explicit fixture mode and permission review skipped. Real WebView2 registration and content script, refusal/cancellation and stage cleanup. No live Store, production TLS or actual foreground permission UI qualification.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
