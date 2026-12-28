[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A download whose connection drops part-way (owner report 2026-12-10: "it still shows network error but it still downloads"), on an OWNED
# disposable profile with a loopback server; no input is sent. The runtime continues a resumed file as a NEW operation; Raijin must show one
# row with real progress, never the stale error beside it.
#  resumable (Accept-Ranges + ETag): the drop shows Network error with Resume (or the runtime continues by itself); then one row moves on
#  with progress and Pause, no error text; it completes with the exact bytes.  not resumable: the drop offers Retry; after Retry one row remains and completes exactly.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/dlresume-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$total=4MB;$blob=New-Object byte[] $total;(New-Object Random 7).NextBytes($blob)
$sha=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($blob)).Replace('-','')
$serve={param($port,$total)
 $blob=New-Object byte[] $total;(New-Object Random 7).NextBytes($blob);$seen=@{}
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();Write-Output 'listening'
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};$range=$null;while(($h=$r.ReadLine())){if($h -match '^Range: bytes=(\d+)-'){$range=[int]$matches[1]}}
   $name=if($line -match 'GET /(\w+)\.bin'){$matches[1]}else{''};$seen[$name]=1+[int]$seen[$name]
   if(!$name){$b=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>dl</title>');$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length);continue}
   $ranges=if($name -eq 'resumable'){"Accept-Ranges: bytes`r`nETag: `"fixed-1`"`r`n"}else{"Accept-Ranges: none`r`nCache-Control: no-store`r`n"}
   $from=0;$code='200 OK';$extra=''
   if($null -ne $range -and $name -eq 'resumable'){$from=$range;$code='206 Partial Content';$extra="Content-Range: bytes $range-$($total-1)/$total`r`n"}
   $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $code`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=$name.bin`r`nContent-Length: $($total-$from)`r`n$ranges$extra" + "Connection: close`r`n`r`n");$s.Write($hd,0,$hd.Length)
   $drop=$seen[$name] -eq 1  # the first transfer of each file breaks after 1 MB with a reset
   for($o=$from;$o -lt $total;$o+=64KB){if($drop -and $o -ge 1MB){$c.Client.LingerState=New-Object Net.Sockets.LingerOption($true,0);break};$s.Write($blob,$o,[Math]::Min(64KB,$total-$o));Start-Sleep -Milliseconds 120}
  }catch{}finally{try{$c.Close()}catch{}}}}finally{$l.Stop()}}
function Cmd($t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50}}
function Bar{Cmd 'state';Start-Sleep -Milliseconds 200;$f=Join-Path $data native-downloads-state.txt;if((Get-Content $f -Raw) -match 'taskbar=([A-Za-z]+)'){$matches[1]}else{'?'}} # the overall bar under the downloads button and on the taskbar
function Rows{Cmd 'state';Start-Sleep -Milliseconds 200;$f=Join-Path $data native-downloads-state.txt;@(if(Test-Path $f){(Get-Content $f -Raw) -split "`n"|?{$_ -like 'd=*'}})}
function Field($row,$name){if($row -match "(?:^|;)$name=([^;]*)"){$matches[1]}else{''}}
function WaitFor([scriptblock]$cond,[int]$seconds){$w=[Diagnostics.Stopwatch]::StartNew();do{$rows=Rows;if(& $cond $rows){return $rows};Start-Sleep -Milliseconds 400}while($w.Elapsed.TotalSeconds -lt $seconds);$rows}
function Exact($row){$path=Field $row 'path';for($i=0;$i -lt 30 -and !(Test-Path -LiteralPath $path);$i++){Start-Sleep -Milliseconds 100};(Test-Path -LiteralPath $path) -and (Get-FileHash -LiteralPath $path).Hash -eq $sha} # the final rename can trail the completed state
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,$total
 for($i=0;$i -lt 100 -and 'listening' -notin @(Receive-Job $server -Keep);$i++){Start-Sleep -Milliseconds 100}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 # Each phase samples the panel throughout: a file never has two rows (no stale failed or frozen copy beside the working one).
 function Row($r,$name){@($r|?{(Field $_ 'uri') -like "*/$name.bin"})}
 function Phase($name,[int]$seconds,[scriptblock]$onStuck){$w=[Diagnostics.Stopwatch]::StartNew();$most=0;$stuck=$false;$moving=$false;$rows=@()
  do{$rows=Rows;$x=Row $rows $name;$most=[Math]::Max($most,$x.Count)
   if($x.Count -eq 1 -and (Field $x[0] 'state') -eq '0' -and (Field $x[0] 'actions') -eq 'Pause+Cancel' -and (Field $x[0] 'status') -notmatch 'error|Incomplete' -and [int64](Field $x[0] 'received') -gt 0){$moving=$true}
   if(!$stuck -and $x.Count -eq 1 -and (Field $x[0] 'actions') -match '^(Resume|Retry)'){$stuck=$true;& $onStuck $rows $x[0]}
   if(@($x|?{(Field $_ 'state') -eq '2'}).Count){break};Start-Sleep -Milliseconds 250}while($w.Elapsed.TotalSeconds -lt $seconds)
  @{rows=$rows;x=@(Row $rows $name);most=$most;stuck=$stuck;moving=$moving}}
 # Resumable file: the runtime either stops with Resume offered (pressed) or continues by itself.
 Cmd "navigate-active:http://127.0.0.1:$port/resumable.bin"
 $r=Phase 'resumable' 60 {param($rows,$row) Check 'a stopped download shows its error and offers Resume' ((Field $row 'status') -like 'Network error*' -or (Field $row 'status') -like 'Incomplete*') (Field $row 'status');Cmd "download-resume:$([array]::IndexOf($rows,$row))"}
 Check 'the resumable file never shows two rows while it is dropped and continued' ($r.most -eq 1) "most=$($r.most)"
 Check 'the resumable file completes as one row with the exact bytes' ($r.x.Count -eq 1 -and (Field $r.x[0] 'state') -eq '2' -and (Exact $r.x[0])) ($r.rows -join ' || ')
 $bar='';for($k=0;$k -lt 12;$k++){$bar=Bar;if($bar -eq 'None'){break};Start-Sleep -Milliseconds 250}
 Check 'once it is done no download bar is left under the downloads button (owner photo, 2026-12-10)' ($bar -eq 'None') "taskbar=$bar"
 # Not resumable: Retry (pressed if offered) or the runtime's own restart.
 Cmd "navigate-active:http://127.0.0.1:$port/plain.bin"
 $r=Phase 'plain' 60 {param($rows,$row) Cmd "download-retry:$([array]::IndexOf($rows,$row))"}
 Check 'the non-resumable file never shows two rows while it is dropped and restarted' ($r.most -eq 1) "most=$($r.most) stuck=$($r.stuck)"
 Check 'the non-resumable file completes as one row with the exact bytes' ($r.x.Count -eq 1 -and (Field $r.x[0] 'state') -eq '2' -and (Exact $r.x[0])) ($r.rows -join ' || ')
 $bar='';for($k=0;$k -lt 12;$k++){$bar=Bar;if($bar -eq 'None'){break};Start-Sleep -Milliseconds 250}
 Check 'after the restarted file is done no download bar is left' ($bar -eq 'None') "taskbar=$bar"
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server -Force}
 $failure=if($checks.Count -lt 6){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
