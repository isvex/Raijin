[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native translation files (0.9.47+): a loopback server stands in for Mozilla's catalog and file hosts (only in the
# shell's --test-open-file mode, via RAIJIN_TEST_TRANSLATION_BASE). Checks verified download, offline reuse, rejection of
# a file that does not match its published fingerprint, refusal to follow a redirect, and removal. No external traffic.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function State($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-translation-state.txt));@{status=$l[0];extra=$l[1]}}
function Wait-Done($o){for($i=0;$i -lt 120;$i++){$s=State $o;if($s.status -notlike 'working:*' -and $s.status -ne 'idle'){return $s};Start-Sleep -Milliseconds 250};State $o}
# Fixture files: random bytes, their SHA-256 and the published records.
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-translation-files-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$rng=[Security.Cryptography.RandomNumberGenerator]::Create();$sha=[Security.Cryptography.SHA256]::Create()
function Blob($n){$b=New-Object byte[] $n;$rng.GetBytes($b);$b}
function Hex($b){($sha.ComputeHash($b)|%{$_.ToString('x2')}) -join ''}
$files=@{}
function Add-File($loc,$bytes){$files[$loc]=$bytes;[IO.File]::WriteAllBytes((Join-Path $work ($loc -replace '/','_')),$bytes)}
$deModel=Blob 20000;$deVocab=Blob 5000;$frModel=Blob 9000;$frVocab=Blob 3000;$esModel=Blob 4000;$esVocab=Blob 2000;$engine=Blob 12000
Add-File 'm/deen-model.bin' $deModel;Add-File 'm/deen-vocab.spm' $deVocab;Add-File 'm/enfr-model.bin' (Blob 9000);Add-File 'm/enfr-vocab.spm' $frVocab;Add-File 'm/enes-vocab.spm' $esVocab;Add-File 'w/engine.wasm' $engine
function Rec($kind,$from,$to,$ver,$bytes,$loc,$name){"{`"name`":`"$name`",`"fileType`":`"$kind`",`"fromLang`":`"$from`",`"toLang`":`"$to`",`"version`":`"$ver`",`"filter_expression`":`"`",`"attachment`":{`"hash`":`"$(Hex $bytes)`",`"size`":$($bytes.Length),`"location`":`"$loc`"}}"}
$models="{`"data`":[$((Rec model de en 1.0 $deModel 'm/deen-model.bin' 'model.deen.intgemm8.bin'),(Rec vocab de en 1.0 $deVocab 'm/deen-vocab.spm' 'vocab.deen.spm'),(Rec model en fr 1.0 $frModel 'm/enfr-model.bin' 'model.enfr.intgemm8.bin'),(Rec vocab en fr 1.0 $frVocab 'm/enfr-vocab.spm' 'vocab.enfr.spm'),(Rec model en es 1.0 $esModel 'm/enes-model.bin' 'model.enes.intgemm8.bin'),(Rec vocab en es 1.0 $esVocab 'm/enes-vocab.spm' 'vocab.enes.spm') -join ',')]}"
$engines="{`"data`":[{`"name`":`"bergamot-translator`",`"version`":`"3.1`",`"attachment`":{`"hash`":`"$(Hex $engine)`",`"size`":$($engine.Length),`"location`":`"w/engine.wasm`"}}]}"
[IO.File]::WriteAllText((Join-Path $work 'models.json'),$models);[IO.File]::WriteAllText((Join-Path $work 'engines.json'),$engines)
$hits=Join-Path $work 'hits.txt'
$port=Free-Port
$server=Start-Job -ArgumentList $port,$work,$hits -ScriptBlock{param($port,$work,$hits);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($hits,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(($path)+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}};$status='200 OK';$extra='';$body=$null
 switch -regex ($path){'^/catalog/translations-models/records$'{$body=[IO.File]::ReadAllBytes((Join-Path $work 'models.json'));break}'^/catalog/translations-wasm/records$'{$body=[IO.File]::ReadAllBytes((Join-Path $work 'engines.json'));break}'^/files/m/enes-model\.bin$'{$status='302 Found';$extra="Location: http://127.0.0.1:$port/files/m/deen-model.bin`r`n";$body=[byte[]]@();break}'^/files/(.+)$'{$f=Join-Path $work ($Matches[1] -replace '/','_');if(Test-Path $f){$body=[IO.File]::ReadAllBytes($f)}else{$status='404 Not Found';$body=[byte[]]@()}}default{$status='404 Not Found';$body=[byte[]]@()}}
 $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`n${extra}Content-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);if($body.Length){$s.Write($body,0,$body.Length)}}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
function Hits{if(Test-Path $hits){@(Get-Content $hits)}else{@()}}
try{
 $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-translation-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
 $old=$env:RAIJIN_TEST_TRANSLATION_BASE;$env:RAIJIN_TEST_TRANSLATION_BASE="http://127.0.0.1:$port"
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:RAIJIN_TEST_TRANSLATION_BASE=$old
 $o=@{p=$p;data=$data};$running.Add($o);for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}}
 $before=(State $o).extra
 Cmd $o 'translation-prepare:de>en';$s=Wait-Done $o;$folder=Join-Path $data Translations
 $stored=@(Get-ChildItem $folder -File|?{$_.BaseName -match '^[0-9a-f]{64}$'}).Name
 Check 'a direction downloads with every file verified and stored by fingerprint' ($s.status -eq 'ready:downloaded:de>en' -and $stored.Count -eq 3 -and $stored -contains "$(Hex $deModel).bin" -and $stored -contains "$(Hex $engine)" -and $before -eq 'stored=0;estimateDeFr=75') "status=$($s.status) files=$($stored.Count) before=$before"
 Check 'the installed list records the direction' ((Get-Content (Join-Path $folder installed.v1) -Raw) -like "de>en`t*") 'installed.v1'
 $n=(Hits).Count;Cmd $o 'translation-prepare:de>en';$s=Wait-Done $o
 Check 'an installed direction is used with no network' ($s.status -eq 'ready:local:de>en' -and (Hits).Count -eq $n) "status=$($s.status) requests=$((Hits).Count-$n)"
 Cmd $o 'translation-prepare:en>fr';$s=Wait-Done $o;$left=@(Get-ChildItem $folder -File|?{$_.Name -like '*.part' -or $_.BaseName -eq (Hex $frModel)})
 Check 'a file that does not match its published fingerprint is rejected and not kept' ($s.status -like 'failed:*fingerprint*' -and $left.Count -eq 0) "status=$($s.status) leftovers=$($left.Count)"
 $n=(Hits).Count;Cmd $o 'translation-prepare:en>es';$s=Wait-Done $o;$new=@(Hits)[$n..((Hits).Count-1)]
 Check 'a redirect is refused, not followed' ($s.status -like 'failed:*redirect*' -and ($new|?{$_ -eq '/files/m/deen-model.bin'}).Count -eq 0) "status=$($s.status) new=$($new -join ',')"
 Cmd $o 'translation-remove';$after=(State $o).extra
 Check 'removing translation files frees them' ($after -eq 'stored=0;estimateDeFr=75' -and !(Test-Path (Join-Path $folder installed.v1))) $after
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned data and a loopback stand-in for Mozilla (test mode only). Real Mozilla hosts, HTTPS certificate validation and proxies are not exercised by this suite (unit tests cover the host allowlist).'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
