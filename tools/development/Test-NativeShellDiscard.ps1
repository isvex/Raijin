[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Discarding long-idle background tabs (discard.rs), end to end on the owned test channel: the `discard:<i>` command runs the same probe-then-discard path
# the 10 s sweep uses, with the hidden-time threshold waived. Checks: a clean hidden tab is discarded (web view closed, address kept); a tab holding unsent input,
# a pinned tab and the active tab are not; selecting a discarded tab loads it again and restores the scroll position. Owned disposable profile, loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$pages=@{
 '/long'='<!doctype html><title>LONG</title><body style="margin:0"><div style="height:6000px">tall</div><script>addEventListener("load",()=>{scrollTo(0,1500);setTimeout(()=>document.title="LONG y="+Math.round(scrollY),300)});addEventListener("scroll",()=>document.title="LONG y="+Math.round(scrollY))</script>';
 '/dirty'='<!doctype html><title>DIRTY</title><input id=i value=""><script>addEventListener("load",()=>{document.getElementById("i").value="unsent draft"})</script>';
 '/long-again'='<!doctype html><title>LONG</title><body style="margin:0"><div style="height:6000px">tall</div><script>addEventListener("scroll",()=>document.title="LONG y="+Math.round(scrollY));addEventListener("load",()=>setTimeout(()=>document.title="LONG y="+Math.round(scrollY),1500))</script>';
 '/plain'='<!doctype html><title>PLAIN</title><p>plain page</p>';
 '/pinned'='<!doctype html><title>PINNED</title><p>pinned page</p>';
 '/frames'='<!doctype html><title>FRAMES</title><iframe src="/clean?1"></iframe><iframe src="/clean?2"></iframe><iframe src="/clean?3"></iframe><iframe src="/clean?4"></iframe><iframe src="/clean?5"></iframe><iframe src="/dirty"></iframe>';
 '/clean'='<!doctype html><title>c</title><p>frame</p>';
 '/active'='<!doctype html><title>ACTIVE</title><p>active page</p>'}
$port=Free-Port;$gate=[Net.HttpListener]::new();$gate.Prefixes.Add("http://127.0.0.1:$port/");$gate.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($l,$pg)$hits=0;while($l.IsListening){try{$x=$l.GetContext();$path=$x.Request.Url.AbsolutePath;if($path -eq '/long'){$hits++;if($hits -gt 1){$path='/long-again'}};$b=[Text.Encoding]::UTF8.GetBytes($(if($pg.ContainsKey($path)){$pg[$path]}else{'<title>x</title>'}));$x.Response.ContentType='text/html; charset=utf-8';$x.Response.AddHeader('Cache-Control','no-store');$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($gate).AddArgument($pages);[void]$ps.BeginInvoke()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-discard-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Tabs{Cmd 'state';Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab=\d+;'}|%{$f=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$f[$k]=$v};[pscustomobject]$f}}
function Idx($id){@(Tabs)|?{$_.id -eq "$id"}|%{[int]$_.tab}}
function Tab($id){@(Tabs)|?{$_.id -eq "$id"}|Select-Object -First 1}
function Titles{Cmd 'state';(Get-Content (Join-Path $data native-tools-state.txt))[0]}
function Wait-Title($pattern,[int]$sec=15){for($i=0;$i -lt $sec*4;$i++){$t=Titles;if($t -match $pattern){return $t};Start-Sleep -Milliseconds 250};Titles}
function Open($path){Cmd 'new-tab';Start-Sleep -Milliseconds 800;Cmd "navigate-active:http://127.0.0.1:$port$path";Start-Sleep 2}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 Cmd "navigate-active:http://127.0.0.1:$port/long";[void](Wait-Title 'LONG y=1500');Start-Sleep 1
 Open '/dirty';Open '/plain';Open '/pinned';Cmd 'pin:3';Open '/active'
 # Tab ids in creation order: 1 long, 2 dirty, 3 plain, 4 pinned, 5 active (pinning moves a tab to the front, so tabs are addressed by id).
 Check 'five tabs are open, the last one active, one pinned' ((@(Tabs)).Count -eq 5 -and (Tab 5).active -eq 'True' -and (Tab 4).pinned -eq 'True') "tabs=$((@(Tabs)).Count)"
 Cmd "discard:$(Idx 1)";Start-Sleep 2
 Check 'a clean hidden tab is discarded: its web view is closed and its address kept' ((Tab 1).discarded -eq 'True' -and (Tab 1).deferred -eq 'True') "discarded=$((Tab 1).discarded) deferred=$((Tab 1).deferred)"
 Cmd "discard:$(Idx 2)";Start-Sleep 2
 Check 'a hidden tab that holds unsent input is NOT discarded' ((Tab 2).discarded -eq 'False') "discarded=$((Tab 2).discarded)"
 Cmd "discard:$(Idx 4)";Start-Sleep 2
 Check 'a pinned tab is NOT discarded' ((Tab 4).discarded -eq 'False') "discarded=$((Tab 4).discarded)"
 Cmd "discard:$(Idx 5)";Start-Sleep 2
 Check 'the tab being used is NOT discarded' ((Tab 5).discarded -eq 'False') "discarded=$((Tab 5).discarded)"
 Cmd "select:$(Idx 1)";$title=Wait-Title 'LONG y=1[45]\d\d' 20
 Check 'selecting a discarded tab loads it again, restores its scroll position and clears the discarded mark' ((Tab 1).discarded -eq 'False' -and $title -match 'LONG y=1(4[5-9]|5[0-4])\d') "title=$title discarded=$((Tab 1).discarded)"
 Cmd "select:$(Idx 3)";Cmd "discard:$(Idx 1)";Start-Sleep 2
 Check 'a tab can be discarded again after it is used' ((Tab 1).discarded -eq 'True') "discarded=$((Tab 1).discarded)"
 Open '/frames';Start-Sleep 2;Cmd "select:$(Idx 3)";Cmd "discard:$(Idx 6)";Start-Sleep 3
 Check 'unsent input in a sixth embedded frame also keeps the tab' ((Tab 6).discarded -eq 'False') "discarded=$((Tab 6).discarded)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $gate.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback fixture.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
