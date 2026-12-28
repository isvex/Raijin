[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate,[int]$Cycles=6)
# Download operations and retained WebView2 controllers when source tabs are closed during active downloads (downloads.rs).
# A closed tab whose downloads still run keeps its controller (hidden, `retained`) until its last transfer ends; finished records keep their
# operation (`heldOps`) until removed or cleared; `runningOps` are live transfers. Read from the fixture state snapshot after each settled batch.
#  A. Cycles: open a tab, start a slow download there, verify it runs, close the tab, open a replacement; alternately let it complete or cancel it.
#  B. Two transfers from one tab, close it, the smaller completes while the larger runs (controller must stay), then the larger ends -> released.
#  C. One transfer each from two tabs, close both, cancel one and complete the other; each result must belong to its transfer; replacements usable.
#  D. Control: the same number of tab open/close cycles without downloads, for the memory comparison.
# Throttled loopback servers (three slots, ~1.6 MB/s each) send distinct deterministic payloads (seeded 64 KB block, distinct sizes); completed
# files are checked by SHA-256, cancellations by native state (interrupted, user canceled) and no file. An ordinary tab stays open throughout.
# Owned disposable profile; files only under <data>\downloads. Fault-injection or normal build with --test-open-file.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$samples=[Collections.Generic.List[object]]::new();$transfers=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$peak=0
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Block([int]$seed){$b=New-Object byte[] 65536;for($j=0;$j -lt 65536;$j++){$b[$j]=[byte](($j*131+$seed*17+($j -shr 8)*7) -band 255)};$b}
function Expected([int]$seed,[long]$size){$b=Block $seed;$h=[Security.Cryptography.SHA256]::Create();try{$left=$size;while($left -gt 0){$n=[int][Math]::Min(65536,$left);[void]$h.TransformBlock($b,0,$n,$null,0);$left-=$n};[void]$h.TransformFinalBlock(@(),0,0);[BitConverter]::ToString($h.Hash).Replace('-','')}finally{$h.Dispose()}}
$slotScript={param($port)
 function Block([int]$seed){$b=New-Object byte[] 65536;for($j=0;$j -lt 65536;$j++){$b[$j]=[byte](($j*131+$seed*17+($j -shr 8)*7) -band 255)};$b}
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $path=($line -split ' ')[1];$name=($path -split '[/?]')[2];$q=@{};foreach($kv in (($path -split '\?',2)[1] -split '&')){$k,$v=$kv -split '=',2;$q[$k]=$v}
   $size=[long]$q.size;$b=Block ([int]$q.seed)
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=`"$name`"`r`nContent-Length: $size`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length)
   $sent=0;while($sent -lt $size){$n=[int][Math]::Min(65536,$size-$sent);$s.Write($b,0,$n);$sent+=$n;Start-Sleep -Milliseconds 40}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$slots=@(Free-Port;Free-Port;Free-Port);$pagePort=Free-Port
$jobs=@($slots|ForEach-Object{Start-Job -ArgumentList $_ -ScriptBlock $slotScript})
$jobs+=Start-Job -ArgumentList $pagePort -ScriptBlock{param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $t=(($line -split ' ')[1] -split '[/?]')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>page $t</title><h1>page $t</h1>")
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$data=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA ('RaijinDevTests\native-download-lifetime-'+[guid]::NewGuid().ToString('N').Substring(0,10))));[void][IO.Directory]::CreateDirectory($data);$rt=$null
$downloadsDir=Join-Path $data downloads
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*20 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50}}
function Snap{Cmd 'state';Start-Sleep -Milliseconds 150;$lines=[IO.File]::ReadAllLines((Join-Path $data native-downloads-state.txt));$h=@{};foreach($kv in ($lines[0] -split ';')){$k,$v=$kv -split '=',2;$h[$k]=$v}
 $d=@($lines|Where-Object{$_ -match '^d=\d+;'}|ForEach-Object{$o=@{};$line=$_;$st=($line -split ';status=',2)[1];foreach($kv in (($line -split ';status=',2)[0] -split ';')){$k,$v=$kv -split '=',2;$o[$k]=$v};$o.status=$st;[pscustomobject]$o})
 $tabs=@([IO.File]::ReadAllLines((Join-Path $data native-state.txt))|Where-Object{$_ -like 'tab=*'})
 [pscustomobject]@{retained=[int]$h.retained;retainedTabs=$h.retainedTabs;heldOps=[int]$h.heldOps;runningOps=[int]$h.runningOps;d=$d;tabs=$tabs}}
function Find($snap,$uri){$snap.d|Where-Object{$_.uri -eq $uri}|Select-Object -First 1}
function Wait-For([scriptblock]$cond,[int]$sec=60){$deadline=(Get-Date).AddSeconds($sec);do{$s=Snap;if(& $cond $s){return $s};Start-Sleep -Milliseconds 300}while((Get-Date) -lt $deadline);$s}
function Tree{$ids=@($p.Id);$ws=0.0;$priv=0.0;$n=0;foreach($x in @(Get-CimInstance Win32_Process|Where-Object{$_.ProcessId -eq $p.Id -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -and $_.CommandLine.Contains($data))})){$priv+=[double]$x.PrivatePageCount;$ws+=[double]$x.WorkingSetSize;$n++};[pscustomobject]@{privateMB=[math]::Round($priv/1MB,1);wsMB=[math]::Round($ws/1MB,1);processes=$n}}
function Sample($label){$s=Snap;$t=Tree;$script:peak=[Math]::Max($script:peak,$s.retained);$samples.Add([pscustomobject]@{label=$label;retained=$s.retained;heldOps=$s.heldOps;runningOps=$s.runningOps;records=$s.d.Count;tabs=$s.tabs.Count;privateMB=$t.privateMB;wsMB=$t.wsMB;processes=$t.processes});$s}
function TabCount{(Snap).tabs.Count}
$seed=0
function New-Transfer($slot,[long]$size){$script:seed++;$name="dl$($script:seed).bin";$u="http://127.0.0.1:$($slots[$slot])/f/$name`?size=$size&seed=$($script:seed)";$t=[pscustomobject]@{name=$name;uri=$u;size=$size;seed=$script:seed;sha=(Expected $script:seed $size);want='';result='';detail=''};$transfers.Add($t);$t}
function Open-Tab($label){[IO.File]::AppendAllText((Join-Path $data open.txt),"http://127.0.0.1:$pagePort/$label`n");$n0=TabCount;$deadline=(Get-Date).AddSeconds(10);while((TabCount) -le $n0 -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 200};$i=(TabCount)-1;Cmd "select:$i";Start-Sleep -Milliseconds 800;$i}
function Start-Download($t){Cmd "navigate-active:$($t.uri)";$s=Wait-For {param($x)$r=Find $x $t.uri;$r -and $r.running -eq 'true' -and [long]$r.received -gt 0} 20;$r=Find $s $t.uri;if(!$r -or $r.running -ne 'true'){throw "download did not start: $($t.name)"};$r}
function Close-Tab([int]$i){Cmd "close:$i";Start-Sleep -Milliseconds 600}
function Index-Of($t){$s=Snap;for($i=0;$i -lt $s.d.Count;$i++){if($s.d[$i].uri -eq $t.uri){return $i}};-1}
function Cancel($t){$i=Index-Of $t;Cmd "download-cancel:$i"}
function Settle($label){$s=Wait-For {param($x)$x.runningOps -eq 0 -and $x.retained -eq 0} 90;Sample $label}
function Verify($t){$s=Snap;$r=Find $s $t.uri;$file=Join-Path $downloadsDir $t.name;$t.detail="state=$($r.state) reason=$($r.reason) path=$($r.path)"
 if($t.want -eq 'complete'){$ok=$r.state -eq '2' -and $r.path -eq $file -and (Test-Path -LiteralPath $file) -and (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -eq $t.sha;$t.result=if($ok){'complete, sha ok'}else{'BAD'}}
 else{$partials=@(Get-ChildItem $downloadsDir -Filter "$($t.name)*" -ErrorAction SilentlyContinue);$ok=$r.state -eq '1' -and $r.reason -eq '26' -and $partials.Count -eq 0;$t.result=if($ok){'canceled, no file'}else{"BAD ($($partials.Name -join ','))"}}
 Check "$($t.name) ($($t.want)) ends as asked" $ok $t.detail}
try{
 $a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($InPrivate){$a+='--inprivate'}
 $p=Start-Process $NativeExe -ArgumentList $a -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 Cmd "navigate-active:http://127.0.0.1:$pagePort/ordinary";Start-Sleep 2
 $s=Sample 'baseline';$rt=(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($data)}|Select-Object -First 1).ExecutablePath;Check 'baseline: nothing retained, no operations' ($s.retained -eq 0 -and $s.heldOps -eq 0 -and $s.runningOps -eq 0) "retained=$($s.retained) held=$($s.heldOps) running=$($s.runningOps)"
 # D (control first, then again at the end): tab open/close cycles without downloads
 for($c=1;$c -le $Cycles;$c++){$i=Open-Tab "ctl$c";Close-Tab $i};$s=Settle 'control-1'
 # A
 for($c=1;$c -le $Cycles;$c++){
  $t=New-Transfer 0 (6MB+$c*65536);$t.want=if($c%2){'complete'}else{'cancel'}
  $i=Open-Tab "a$c";[void](Start-Download $t);Close-Tab $i;$x=Snap
  Check "A$c the closed source tab's controller is retained while its download runs" ($x.retained -eq 1 -and $x.runningOps -eq 1) "retained=$($x.retained) running=$($x.runningOps)"
  [void](Open-Tab "a$c-replacement");$script:peak=[Math]::Max($script:peak,$x.retained)
  if($t.want -eq 'cancel'){Cancel $t}
  $x=Settle "A$c";Verify $t
  Check "A$c settles: controller released, no running operation" ($x.retained -eq 0 -and $x.runningOps -eq 0) "retained=$($x.retained) running=$($x.runningOps)"
  Close-Tab ((TabCount)-1) # the replacement, so the tab count stays comparable
 }
 # B
 foreach($c in 1,2){
  $small=New-Transfer 0 (5MB+$c*65536);$small.want='complete';$large=New-Transfer 1 (12MB+$c*65536);$large.want=if($c -eq 1){'complete'}else{'cancel'}
  $i=Open-Tab "b$c";[void](Start-Download $small);[void](Start-Download $large);Close-Tab $i
  $x=Snap;$script:peak=[Math]::Max($script:peak,$x.retained);Check "B$c one retained controller for two running transfers" ($x.retained -eq 1 -and $x.runningOps -eq 2) "retained=$($x.retained) running=$($x.runningOps)"
  $x=Wait-For {param($y)(Find $y $small.uri).state -eq '2'} 60;Verify $small
  $x=Snap;Check "B$c the controller stays while the other transfer runs" ($x.retained -eq 1 -and $x.runningOps -eq 1 -and (Find $x $large.uri).running -eq 'true') "retained=$($x.retained) running=$($x.runningOps)"
  if($large.want -eq 'cancel'){Cancel $large}
  $x=Settle "B$c";Verify $large
  Check "B$c released after the last transfer ends" ($x.retained -eq 0 -and $x.runningOps -eq 0) "retained=$($x.retained) running=$($x.runningOps)"
 }
 # C
 foreach($c in 1,2){
  $one=New-Transfer 0 (14MB+$c*65536);$two=New-Transfer 1 (14MB+2*65536+$c*65536)
  if($c -eq 1){$one.want='cancel';$two.want='complete'}else{$one.want='complete';$two.want='cancel'}
  $i1=Open-Tab "c$c-1";[void](Start-Download $one);$i2=Open-Tab "c$c-2";[void](Start-Download $two)
  Close-Tab $i2;Close-Tab $i1;$x=Snap;$script:peak=[Math]::Max($script:peak,$x.retained)
  Check "C$c two closed source tabs, two retained controllers" ($x.retained -eq 2 -and $x.runningOps -eq 2) "retained=$($x.retained) tabs=$($x.retainedTabs) running=$($x.runningOps)"
  $r1=Open-Tab "c$c-r1";$r2=Open-Tab "c$c-r2"
  $cancelled=if($one.want -eq 'cancel'){$one}else{$two};$completed=if($one.want -eq 'cancel'){$two}else{$one}
  Cancel $cancelled;$x=Wait-For {param($y)(Find $y $cancelled.uri).state -eq '1' -and $y.retained -eq 1} 20
  Check "C$c cancelling one releases exactly one controller" ($x.retained -eq 1 -and $x.runningOps -eq 1 -and (Find $x $completed.uri).running -eq 'true') "retained=$($x.retained) running=$($x.runningOps)"
  $x=Settle "C$c";Verify $cancelled;Verify $completed
  Cmd "select:$r1";Cmd "navigate-active:http://127.0.0.1:$pagePort/usable$c";Start-Sleep 2;$tab=@((Snap).tabs)[$r1]
  Check "C$c a replacement tab is usable" ($tab -match "loading=false" -and $tab -match ';active=true;') ($tab -replace ';httpBlocked.*','')
  Close-Tab $r2;Close-Tab $r1
 }
 # D again: the same open/close control after the download work
 for($c=1;$c -le $Cycles;$c++){$i=Open-Tab "ctl2-$c";Close-Tab $i};$s=Settle 'control-2'
 $done=@($transfers).Count
 Check 'after all cases: no retained controller, no running operation, one held operation per finished record' ($s.retained -eq 0 -and $s.runningOps -eq 0 -and $s.heldOps -eq $s.d.Count -and $s.d.Count -eq $done) "retained=$($s.retained) running=$($s.runningOps) held=$($s.heldOps) records=$($s.d.Count) transfers=$done"
 Check 'every file stays inside the owned fixture' (@((Snap).d|Where-Object{$_.path -and -not $_.path.StartsWith($downloadsDir,[StringComparison]::OrdinalIgnoreCase)}).Count -eq 0) $downloadsDir
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 $exit=$null;if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $own=Join-Path $data exit-ownership.txt;if(Test-Path $own){$exit=[IO.File]::ReadAllText($own).Trim()}
 $history=Test-Path (Join-Path $data native-downloads.v1)
 foreach($j in $jobs){Stop-Job $j;Remove-Job $j}
 $checks.Add(@{name=$(if($InPrivate){'private: no download history is written'}else{'normal: download history is saved'});success=($history -ne [bool]$InPrivate);value="history=$history"})
 $checks.Add(@{name='exit: nothing retained, no operation held after shutdown';success=($exit -match 'retained=0;downloadOps=0');value="$exit"})
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;cycles=$Cycles;failure=$failure;checks=$checks.ToArray();transfers=$transfers.ToArray();samples=$samples.ToArray();peakRetained=$peak;exitOwnership=$exit;historyFileWritten=$history;webView2=$rt;
   scope='Owned disposable profile, files under <data>\downloads, throttled loopback servers, fixture command channel only.'}|ConvertTo-Json -Depth 6|Set-Content -LiteralPath $Output
}
$samples|Format-Table -AutoSize|Out-String -Width 200
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success -AutoSize|Out-String -Width 200
