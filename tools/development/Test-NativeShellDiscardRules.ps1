[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][ValidateSet('Idle30','Pressure5')][string]$Rule)
# The REAL discard thresholds with no shortened test timer (long: Idle30 about 33 minutes, Pressure5 about 8). Idle30: with Windows memory normal, a hidden clean tab is frozen by the
# 5-minute sleep rule, is NOT discarded by 25 minutes, and IS discarded between 29.5 and 32.5 minutes after it was hidden. Pressure5: with the fault build pretending Windows memory use is 90 %
# (RAIJIN_TEST_MEMORY_LOAD; the real 85 % rule and the real 5-minute threshold), the tab is NOT discarded at 4 minutes and IS between 4.8 and 7 minutes. In both, a hidden tab holding unsent input
# and the active tab are never discarded. Owned disposable profile, loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$pages=@{'/clean'='<!doctype html><title>CLEAN</title><p>clean page</p>';'/dirty'='<!doctype html><title>DIRTY</title><input id=i value=""><script>addEventListener("load",()=>{document.getElementById("i").value="unsent draft"})</script>';'/active'='<!doctype html><title>ACTIVE</title><p>active</p>'}
$port=Free-Port;$gate=[Net.HttpListener]::new();$gate.Prefixes.Add("http://127.0.0.1:$port/");$gate.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($l,$pg)while($l.IsListening){try{$x=$l.GetContext();$b=[Text.Encoding]::UTF8.GetBytes($(if($pg.ContainsKey($x.Request.Url.AbsolutePath)){$pg[$x.Request.Url.AbsolutePath]}else{'<title>x</title>'}));$x.Response.ContentType='text/html; charset=utf-8';$x.Response.AddHeader('Cache-Control','no-store');$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($gate).AddArgument($pages);[void]$ps.BeginInvoke()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-discard-rule-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Tabs{Cmd 'state';Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab=\d+;'}|%{$f=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$f[$k]=$v};[pscustomobject]$f}}
function Tab($id){@(Tabs)|?{$_.id -eq "$id"}|Select-Object -First 1}
function Open($path){Cmd 'new-tab';Start-Sleep -Milliseconds 800;Cmd "navigate-active:http://127.0.0.1:$port$path";Start-Sleep 2}
try{
 if($Rule -eq 'Pressure5'){$env:RAIJIN_TEST_MEMORY_LOAD='90'}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 Remove-Item Env:RAIJIN_TEST_MEMORY_LOAD -ErrorAction SilentlyContinue
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 Cmd "navigate-active:http://127.0.0.1:$port/clean";Start-Sleep 2
 Open '/dirty';Open '/active'
 $hidden=[Diagnostics.Stopwatch]::StartNew()   # tab 1 (clean) became hidden when tab 2 opened, a few seconds before this clock started
 Check 'three tabs are open, the last one active, none discarded yet' ((@(Tabs)).Count -eq 3 -and (Tab 3).active -eq 'true' -and (Tab 1).discarded -eq 'false') "tabs=$((@(Tabs)).Count)"
 if($Rule -eq 'Idle30'){
  $early=$null;$frozenAt=$null
  while($hidden.Elapsed.TotalMinutes -lt 25){Start-Sleep -Seconds 20;$t=Tab 1;if($t.discarded -eq 'true'){$early=[math]::Round($hidden.Elapsed.TotalMinutes,1);break};if(!$frozenAt -and $t.sleeping -eq 'true'){$frozenAt=[math]::Round($hidden.Elapsed.TotalMinutes,1)}}
  Check 'normal memory: the hidden clean tab is frozen by the 5-minute sleep rule and is not discarded before 25 minutes' (!$early -and $frozenAt -ne $null -and $frozenAt -ge 4.5 -and $frozenAt -le 7) "discardedEarlyAtMin=$early frozenAtMin=$frozenAt"
  $at=$null;while($hidden.Elapsed.TotalMinutes -lt 34){Start-Sleep -Seconds 5;if((Tab 1).discarded -eq 'true'){$at=[math]::Round($hidden.Elapsed.TotalMinutes,2);break}}
  Check 'the tab is discarded 30 minutes after it was hidden (29.5 to 32.5 minutes on the test clock)' ($at -ne $null -and $at -ge 29.5 -and $at -le 32.5) "discardedAtMin=$at"
 } else {
  $early=$null;while($hidden.Elapsed.TotalMinutes -lt 4){Start-Sleep -Seconds 10;if((Tab 1).discarded -eq 'true'){$early=[math]::Round($hidden.Elapsed.TotalMinutes,1);break}}
  Check 'under memory pressure the tab is not discarded before the 5-minute sleep delay passes (4 minutes)' (!$early) "discardedEarlyAtMin=$early"
  $at=$null;while($hidden.Elapsed.TotalMinutes -lt 9){Start-Sleep -Seconds 5;if((Tab 1).discarded -eq 'true'){$at=[math]::Round($hidden.Elapsed.TotalMinutes,2);break}}
  Check 'under memory pressure (90 %) the tab is discarded after 5 minutes (4.8 to 7 minutes)' ($at -ne $null -and $at -ge 4.8 -and $at -le 7) "discardedAtMin=$at"
 }
 Check 'the tab with unsent input and the active tab are still not discarded' ((Tab 2).discarded -eq 'false' -and (Tab 3).discarded -eq 'false') "dirty=$((Tab 2).discarded) active=$((Tab 3).discarded)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $gate.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;rule=$Rule;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback fixture, real thresholds.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
