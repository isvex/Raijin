[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native Store extension updates (0.9.57+), as WPF ExtensionService.StoreUpdates/ExtensionUpdateStore: a loopback stand-in
# for the Chrome update service offers signed CRX3 versions made with one disposable in-memory key. Checks: the request
# carries only ID, installed version and engine version; noupdate; a newer same-identity package is held until restart and
# applied before the engine starts; new access waits for review; another window holding the profile defers the swap; a
# refused activation rolls back at the next start and that version is not retried; tampered and foreign-key packages are
# refused; discard. Real WebView2 registration; owned data and loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
. (Join-Path $PSScriptRoot NativeTestCrypto.ps1)
Add-Type -AssemblyName System.IO.Compression
if(Test-Path $Output){throw 'Use fresh output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-extupdates-'+[guid]::NewGuid().ToString('N'));$packages=Join-Path $work packages
[void][IO.Directory]::CreateDirectory($packages)
function Varint([UInt64]$n){$b=[Collections.Generic.List[byte]]::new();do{$v=[byte]($n -band 127);$n=$n -shr 7;if($n){$v=$v -bor 128};$b.Add($v)}while($n);return ,$b.ToArray()}
function Field([int]$n,[byte[]]$bytes){return ,[byte[]]((Varint (($n -shl 3) -bor 2))+(Varint $bytes.Length)+$bytes)}
# A signed CRX3 (RSA-2048) whose ZIP holds manifest.json and content.js.
function Build($key,$name,$manifest){
 $memory=[IO.MemoryStream]::new();$zip=[IO.Compression.ZipArchive]::new($memory,[IO.Compression.ZipArchiveMode]::Create,$true)
 try{foreach($item in @(@('manifest.json',$manifest),@('content.js','void 0;'))){$entry=$zip.CreateEntry($item[0]);$stream=$entry.Open();try{$bytes=[Text.Encoding]::UTF8.GetBytes($item[1]);$stream.Write($bytes,0,$bytes.Length)}finally{$stream.Dispose()}}}finally{$zip.Dispose()}
 [byte[]]$payload=$memory.ToArray();[byte[]]$pub=[RaijinTestCrypto]::Spki($key);[byte[]]$signed=Field 1 ([RaijinTestCrypto]::Sha256($pub))[0..15]
 [byte[]]$data=[Text.Encoding]::ASCII.GetBytes("CRX3 SignedData`0")+[BitConverter]::GetBytes([uint32]$signed.Length)+$signed+$payload
 [byte[]]$proof=(Field 1 $pub)+(Field 2 ([RaijinTestCrypto]::Sign($key,$data)));[byte[]]$header=(Field 2 $proof)+(Field 10000 $signed)
 [byte[]]$file=[Text.Encoding]::ASCII.GetBytes('Cr24')+[BitConverter]::GetBytes([uint32]3)+[BitConverter]::GetBytes([uint32]$header.Length)+$header+$payload
 [IO.File]::WriteAllBytes((Join-Path $packages "$name.crx"),$file);$h=[RaijinTestCrypto]::Sha256($pub)
 @{id=(-join @($h[0..15]|%{[char](97+($_ -shr 4));[char](97+($_ -band 15))}));sha256=[RaijinTestCrypto]::Hex([RaijinTestCrypto]::Sha256($file));size=$file.Length}|ConvertTo-Json|Set-Content (Join-Path $packages "$name.json")
}
function Manifest($version,$perms='"storage"',$js='content.js'){"{`"manifest_version`":3,`"name`":`"Raijin Update Fixture`",`"version`":`"$version`",`"permissions`":[$perms],`"content_scripts`":[{`"matches`":[`"http://127.0.0.1/*`"],`"js`":[`"$js`"]}]}"}
$key=[RaijinTestCrypto]::NewKey('rsa2048');$other=[RaijinTestCrypto]::NewKey('rsa2048')
try{
 Build $key 'v1.0' (Manifest '1.0');Build $key 'v1.1' (Manifest '1.1');Build $key 'v1.2' (Manifest '1.2' '"storage","tabs"')
 Build $key 'v1.3' (Manifest '1.3' '"storage","tabs"' 'missing.js');Build $key 'v1.4' (Manifest '1.4' '"storage","tabs"');Build $other 'foreign' (Manifest '1.5')
}finally{([IDisposable]$key).Dispose();([IDisposable]$other).Dispose()}
$id=(Get-Content (Join-Path $packages v1.0.json) -Raw|ConvertFrom-Json).id
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
function Offer($package,$behavior='ok'){@{package=$package;behavior=$behavior}|ConvertTo-Json|Set-Content (Join-Path $work offer.json)}
Offer none
$server=Start-Job -ArgumentList $port,$work,$id -ScriptBlock {
 param($port,$work,$id)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};$headers=@();while($h=$r.ReadLine()){$headers+=$h}
  $target=($request -split ' ')[1];$path=$target.Split('?')[0];[IO.File]::AppendAllText((Join-Path $work requests.txt),"$target`t$(($headers|?{$_ -match '^(Cookie|Authorization):'}) -join '|')`n")
  $offer=Get-Content (Join-Path $work offer.json) -Raw|ConvertFrom-Json
  if($path -eq '/chrome' -and $target -match 'response=redirect'){$body=[IO.File]::ReadAllBytes((Join-Path $work 'packages/v1.0.crx'))}
  elseif($path -eq '/chrome'){
   if($offer.package -eq 'none'){$check="<updatecheck status=`"noupdate`"/>"}else{$meta=Get-Content (Join-Path $work "packages/$($offer.package).json") -Raw|ConvertFrom-Json;$digest=if($offer.behavior -eq 'digest'){'00'*32}else{$meta.sha256};$version=if($offer.package -eq 'foreign'){'1.5'}else{$offer.package.Substring(1)}
    $check="<updatecheck codebase=`"http://127.0.0.1:$port/package`" hash_sha256=`"$digest`" size=`"$($meta.size)`" version=`"$version`" status=`"ok`"/>"}
   $body=[Text.Encoding]::UTF8.GetBytes("<?xml version=`"1.0`"?><gupdate xmlns=`"http://www.google.com/update2/response`" protocol=`"2.0`"><app appid=`"$id`" status=`"ok`">$check</app></gupdate>")}
  else{$body=[IO.File]::ReadAllBytes((Join-Path $work "packages/$($offer.package).crx"))}
  $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: $($body.Length)`r`nContent-Type: application/octet-stream`r`nConnection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new();$old=$env:RAIJIN_TEST_STORE_BASE
$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data);$ext=Join-Path $data Extensions
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($p,$v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Launch{$env:RAIJIN_TEST_STORE_BASE="http://127.0.0.1:$port";$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:RAIJIN_TEST_STORE_BASE=$old;$running.Add($p)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $p 'ext-list';break}catch{}};$p}
function Close($p){
 # This is an individual window close. The fixture exit command models process shutdown and preserves its session.
 if(!$p.HasExited){
  $p.Refresh()
  if(!$p.CloseMainWindow() -or !$p.WaitForExit(15000)){throw 'The owned extension test window did not close.'}
 }
 [void]$running.Remove($p)
 Start-Sleep 2
}
function Ext($p){Cmd $p 'state';Get-Content (Join-Path $data native-extensions-state.txt) -Raw}
function Upd($p){Cmd $p 'state';Get-Content (Join-Path $data native-extupdates-state.txt) -Raw}
function Wait($p,$what,$pattern){for($i=0;$i -lt 80;$i++){$s=if($what -eq 'ext'){Ext $p}else{Upd $p};if($s -match $pattern){return $s};Start-Sleep -Milliseconds 250};throw "State timeout: $pattern ($s)"}
function Live{(Get-Content (Join-Path ((Get-ChildItem $ext -Directory -Filter 'user-*')[0].FullName) manifest.json) -Raw|ConvertFrom-Json).version}
function Index($p){[array]::IndexOf(@((Ext $p) -split "`n"|?{$_ -like 'ext=*'}|%{($_ -split ';')[0].Substring(4)}),$id)}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 $p=Launch;[void](Wait $p 'ext' 'bundled=true')
 Cmd $p "store-install:${id}:chrome";[void](Wait $p 'ext' "ext=$id;enabled=true;bundled=false;source=chrome;")
 Remove-Item (Join-Path $work requests.txt) -ErrorAction SilentlyContinue
 Cmd $p 'ext-update-check';$u=Wait $p 'upd' "record=$id;failed=;checked=[1-9]";$req=@(Get-Content (Join-Path $work requests.txt))
 Check 'a check sends only the ID, installed version and engine version, without cookies, and noupdate stages nothing' ($req.Count -eq 1 -and $req[0] -match "^/chrome\?prodversion=[0-9.]+&acceptformat=crx3&x=id%3D$id%26v%3D1\.0%26uc`t$" -and $u -notmatch 'pending=') ($req -join ' | ')
 Offer v1.1;Cmd $p 'ext-update-check';$u=Wait $p 'upd' "pending=$id;version=1\.1;review=false;approved=false;applying=false"
 Check 'a newer signed same-identity version is downloaded but the running copy is untouched' ((Live) -eq '1.0' -and @(Get-ChildItem $ext -Filter 'update-*.crx').Count -eq 1 -and @(Get-ChildItem $ext -Directory -Filter 'stage-*').Count -eq 0) "live=$(Live)"
 # Another window on the profile: files are not swapped under it.
 $second=Launch;Check 'a second window on the profile does not replace files in use' ((Live) -eq '1.0' -and (Upd $second) -match "pending=$id;version=1\.1;.*applying=false") "live=$(Live)";Close $second
 Close $p;$p=Launch;$e=Wait $p 'ext' "ext=$id;enabled=true";$u=Wait $p 'upd' "record=$id;failed=;"
 Check 'the next start applies it before the engine runs and the engine confirms it' ((Live) -eq '1.1' -and $u -notmatch 'pending=' -and @(Get-ChildItem $ext -Directory -Filter 'rollback-*').Count -eq 0 -and @(Get-ChildItem $ext -Filter 'update-*.crx').Count -eq 0 -and !(Test-Path (Join-Path $ext "reload-required-$id"))) "live=$(Live) $($u -replace "`n",' ')"
 Offer v1.2;Cmd $p 'ext-update-check';[void](Wait $p 'upd' "pending=$id;version=1\.2;review=true;approved=false")
 Close $p;$p=Launch;[void](Wait $p 'ext' "ext=$id;enabled=true")
 Check 'an update asking for new access is not applied before review' ((Live) -eq '1.1' -and (Upd $p) -match "pending=$id;version=1\.2;review=true;approved=false") "live=$(Live)"
 Cmd $p ("ext-update-review:"+(Index $p));[void](Wait $p 'upd' "pending=$id;version=1\.2;review=true;approved=true")
 Close $p;$p=Launch;[void](Wait $p 'ext' "ext=$id;enabled=true");$u=Wait $p 'upd' "record=$id;failed=;"
 Check 'an approved review applies at the next start' ((Live) -eq '1.2' -and $u -notmatch 'pending=') "live=$(Live)"
 foreach($case in @(@('foreign','ok','identity'),@('v1.4','digest','digest'))){Offer none;Cmd $p 'ext-update-check';[void](Wait $p 'ext' 'status=Extension checks complete');Offer $case[0] $case[1];Cmd $p 'ext-update-check';$e=Wait $p 'ext' 'status=Some checks failed'
  Check "a $($case[2])-changed package is refused and nothing is staged" ((Upd $p) -notmatch 'pending=' -and @(Get-ChildItem $ext -Filter 'update-*.crx').Count -eq 0) (($e -split "`n")[0])}
 # The engine refuses 1.3 (its content script file is missing): rolled back at the next start and not retried.
 Offer v1.3;Cmd $p 'ext-update-check';[void](Wait $p 'upd' "pending=$id;version=1\.3;review=false")
 Close $p;$p=Launch;$e=Wait $p 'ext' 'status=The engine did not accept the updated extension';$u=Upd $p
 Check 'a refused activation is reported and stays pending for rollback' ($u -match "pending=$id;version=1\.3;.*applying=true;reload=true") (($e -split "`n")[0])
 Close $p;$p=Launch;[void](Wait $p 'ext' "ext=$id;enabled=true");$u=Wait $p 'upd' "record=$id;failed=1\.3;"
 Check 'the next start restores the previous version and records the failed one' ((Live) -eq '1.2' -and $u -notmatch 'pending=' -and @(Get-ChildItem $ext -Directory -Filter 'rollback-*').Count -eq 0) "live=$(Live) $($u -replace "`n",' ')"
 Cmd $p 'ext-update-check';Start-Sleep 2;$u=Upd $p
 Check 'the rolled-back version is not downloaded again' ($u -notmatch 'pending=') ($u -replace "`n",' ')
 Offer v1.4;Cmd $p 'ext-update-check';[void](Wait $p 'upd' "pending=$id;version=1\.4")
 Cmd $p ("ext-update-discard:"+(Index $p));$u=Upd $p
 Check 'a newer version stays eligible, and discarding removes the download' ($u -notmatch 'pending=' -and @(Get-ChildItem $ext -Filter 'update-*.crx').Count -eq 0) ($u -replace "`n",' ')
 Cmd $p 'ext-update-auto:0';$u=Upd $p
 Check 'automatic checks can be paused (the rolled-back notice keeps precedence, as WPF)' ($u -match 'auto=false' -and $u -match "record=$id;failed=1\.3;.*update=Update 1\.3 was rolled back") ($u -replace "`n",' ')
 Close $p
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($p in @($running)){Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)};$env:RAIJIN_TEST_STORE_BASE=$old;Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Disposable in-memory RSA-2048 keys and signed CRX3 packages served by a loopback stand-in for the Chrome update service (fixture install path; update review approved through the fixture channel). Real WebView2 registration, pre-engine replacement, confirmation and rollback. No live Store/TLS, the six-hour timer or the foreground review dialog.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
