[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Download progress details (0.10.90): a running transfer shows its speed and time left, the overall progress goes to the taskbar button (ITaskbarList3; the shell
# records what it set), pausing shows the paused state and clears the speed, and finishing returns the taskbar to normal. A throttled loopback server
# (about 2.5 MB/s, 60 MB) is the only network; owned disposable profile.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$port=Free-Port
$srv=Start-Job -ArgumentList $port -ScriptBlock{param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $len=60MB;$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=`"slow.bin`"`r`nContent-Length: $len`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length)
   $chunk=New-Object byte[] 262144;$sent=0;while($sent -lt $len){$n=[Math]::Min($chunk.Length,$len-$sent);$s.Write($chunk,0,$n);$sent+=$n;Start-Sleep -Milliseconds 100}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-download-progress-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Snap{Cmd 'state';$lines=Get-Content (Join-Path $data native-downloads-state.txt);$h=@{};foreach($kv in ($lines[0] -split ';')){$k,$v=$kv -split '=',2;$h[$k]=$v};$d=@($lines|?{$_ -match '^d=\d+;'}|%{$o=@{};foreach($kv in ($_ -replace ';status=.*$','' -split ';')){$k,$v=$kv -split '=',2;$o[$k]=$v};$o.status=($_ -replace '^.*;status=','');[pscustomobject]$o});@{head=$h;d=$d}}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 Cmd "navigate-active:http://127.0.0.1:$port/slow.bin";Start-Sleep 6
 $a=Snap;$d=$a.d[0]
 Check 'the transfer is running and reports its speed' ($d.running -eq 'true' -and [int64]$d.speed -gt 500000 -and [int64]$d.speed -lt 20000000) "speed=$($d.speed) received=$($d.received)"
 Check 'the status line shows size, speed and time left' ($d.status -match 'MB of 60\.0 MB' -and $d.status -match 'MB/s' -and $d.status -match 'left') $d.status
 Check 'the taskbar button shows overall progress' ($a.head.taskbar -eq 'Normal' -and [int]$a.head.taskbarPermille -gt 0 -and [int]$a.head.taskbarPermille -lt 1000) "taskbar=$($a.head.taskbar) permille=$($a.head.taskbarPermille)"
 Start-Sleep 3;$b=Snap
 Check 'progress moves forward' ([int]$b.head.taskbarPermille -gt [int]$a.head.taskbarPermille -and [int64]$b.d[0].received -gt [int64]$d.received) "permille $($a.head.taskbarPermille) -> $($b.head.taskbarPermille)"
 Cmd 'download-pause:0';Start-Sleep 2;$c=Snap
 Check 'pausing shows the paused taskbar state and clears the speed' ($c.d[0].paused -eq 'true' -and $c.head.taskbar -eq 'Paused' -and [int64]$c.d[0].speed -eq 0 -and $c.d[0].status -match '^Paused') "taskbar=$($c.head.taskbar) speed=$($c.d[0].speed) status=$($c.d[0].status)"
 Cmd 'download-resume:0';Start-Sleep 4;$e=Snap
 Check 'resuming brings the speed and the normal taskbar state back' ($e.d[0].running -eq 'true' -and $e.d[0].paused -eq 'false' -and $e.head.taskbar -eq 'Normal') "taskbar=$($e.head.taskbar) status=$($e.d[0].status)"
 $deadline=(Get-Date).AddSeconds(90);do{Start-Sleep 2;$f=Snap}while($f.d[0].state -ne '2' -and (Get-Date) -lt $deadline)
 Check 'the finished download is complete and the taskbar returns to normal' ($f.d[0].state -eq '2' -and $f.head.taskbar -eq 'None' -and $f.d[0].status -match '^Done') "taskbar=$($f.head.taskbar) status=$($f.d[0].status)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 Stop-Job $srv;Remove-Job $srv
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, throttled loopback server.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize

