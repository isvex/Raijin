[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A crash of Raijin itself (crash_log.rs, ADR 0106): the fault build ends with a real panic whose message holds an address, then with a real
# memory fault. Each time the process is gone at once (Windows Error Reporting used to hold it), crash-log.txt names version and place
# but never the message, and Raijin reopened immediately gets its tabs back. Owned profile only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-crash-log-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$log=Join-Path $data crash-log.txt;$started=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Launch{$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$started.Add($p);if((Wait-Window $p 30) -eq [IntPtr]::Zero){throw 'Owned window not found.'};$p}
function Tabs($p){$s=Join-Path $data native-state.txt;Remove-Item $s -ErrorAction SilentlyContinue;Send-NativeCommand $p $data 'state';for($i=0;$i -lt 50 -and !(Test-Path $s);$i++){Start-Sleep -Milliseconds 100};Start-Sleep -Milliseconds 200;@(Get-Content $s|?{$_ -match '^tab='}).Count}
function Crash($p,$how){$f=Join-Path $data "native-commands-$($p.Id).txt";$c=[Diagnostics.Stopwatch]::StartNew();[IO.File]::WriteAllText($f,$how);$gone=$p.WaitForExit(30000);Remove-Item $f -ErrorAction SilentlyContinue;@{gone=$gone;ms=$c.ElapsedMilliseconds}}
try{
 $p=Launch;Start-Sleep 1;foreach($u in 'a','b','c'){Send-NativeCommand $p $data "new-tab`nnavigate-active:http://127.0.0.1:9/$u";Start-Sleep -Milliseconds 700}
 $want=Tabs $p;$session=Join-Path $data native-session.v1
 for($i=0;$i -lt 60 -and !((Test-Path $session) -and @(Get-Content $session|?{$_ -like "tab*"}).Count -ge $want);$i++){Start-Sleep -Milliseconds 500}
 Check 'no crash record before a crash' (!(Test-Path $log) -and $want -eq 4) "tabs=$want"
 $r=Crash $p 'crash-now'
 Check 'after a panic the process is gone at once' ($r.gone -and $r.ms -lt 5000) "gone=$($r.gone) ms=$($r.ms)"
 $text=if(Test-Path $log){[IO.File]::ReadAllText($log)}else{''}
 Check 'the record names the time, version and source line' ($text -match '^\d{10}\t\d+\.\d+\.\d+\tsrc.main\.rs:\d+\r?\n$') $text
 Check 'the message with its address is not recorded' ($text -notmatch 'secret|https') $text
 $p=Launch;Start-Sleep 1;$n=Tabs $p
 Check 'Raijin reopened at once restores the tabs' ($n -eq $want) "tabs=$n of $want"
 Start-Sleep 11;$r=Crash $p 'crash-fault'
 Check 'after a memory fault the process is gone at once' ($r.gone -and $r.ms -lt 5000) "gone=$($r.gone) ms=$($r.ms)"
 $lines=@(Get-Content $log)
 Check 'the record names the fault and its offset' ($lines.Count -eq 2 -and $lines[1] -match '^\d{10}\t\d+\.\d+\.\d+\tRaijin c0000005 at [0-9a-f]+$') ($lines -join ' | ')
 $p=Launch;Start-Sleep 1;$n=Tabs $p
 Check 'Raijin restores the tabs again' ($n -eq $want) "tabs=$n of $want"
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($x in $started){if(!$x.HasExited){Stop-NativeFixture $x $data;[void]$x.WaitForExit(15000)}}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned fault-injection build and profile; a real panic and a real access violation.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
