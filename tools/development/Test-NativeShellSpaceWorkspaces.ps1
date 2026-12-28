[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Spaces as workspaces (0.10.65): focusing a space parks the others and shows the tab last used in it; "show all" opens them again; and the tabs of a parked
# (collapsed) space sleep and are discarded sooner than ordinary background tabs while everything else keeps the ordinary delays (a fault-injection build reads
# RAIJIN_TEST_COLLAPSED_SECS=20 instead of the real 60 s / 5 min). Real sweeps, owned disposable profile, loopback fixture only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$pages=@{};foreach($n in 'a1','a2','b1','b2','free'){$pages["/$n"]="<!doctype html><title>$($n.ToUpper())</title><p>page $n</p>"}
$port=Free-Port;$gate=[Net.HttpListener]::new();$gate.Prefixes.Add("http://127.0.0.1:$port/");$gate.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($l,$pg)while($l.IsListening){try{$x=$l.GetContext();$b=[Text.Encoding]::UTF8.GetBytes($(if($pg.ContainsKey($x.Request.Url.AbsolutePath)){$pg[$x.Request.Url.AbsolutePath]}else{'<title>x</title>'}));$x.Response.ContentType='text/html';$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{}}}).AddArgument($gate).AddArgument($pages);[void]$ps.BeginInvoke()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-space-workspaces-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Rows($prefix){Cmd 'state';Get-Content (Join-Path $data native-state.txt)|?{$_ -match "^$prefix=\d+;"}|%{$f=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$f[$k]=$v};[pscustomobject]$f}}
function Tabs{Rows 'tab'}
function SpacesState{Rows 'space'}
function Tab($id){@(Tabs)|?{$_.id -eq "$id"}|Select-Object -First 1}
function ActiveId{@(Tabs)|?{$_.active -eq 'True'}|Select-Object -First 1|%{[int]$_.id}}
function Open($path){Cmd 'new-tab';Start-Sleep -Milliseconds 800;Cmd "navigate-active:http://127.0.0.1:$port$path";Start-Sleep 2}
try{
 $env:RAIJIN_TEST_COLLAPSED_SECS='20'
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;Remove-Item Env:RAIJIN_TEST_COLLAPSED_SECS
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 Cmd "navigate-active:http://127.0.0.1:$port/a1";Start-Sleep 2
 foreach($path in '/a2','/b1','/b2','/free'){Open $path}
 Cmd 'space-new:0:1:Alpha';Cmd 'space-move:1:0';Cmd 'space-new:2:2:Beta';Cmd 'space-move:3:1'
 $sp=@(SpacesState)
 Check 'two spaces exist with two tabs each, one tab is free' ($sp.Count -eq 2 -and $sp[0].tabs -eq '2' -and $sp[1].tabs -eq '2' -and @(Tabs).Count -eq 5) "spaces=$($sp.Count) tabs=$(@(Tabs).Count)"
 # Use Alpha's second tab, then leave Alpha for Beta: coming back must show that tab again.
 Cmd 'space-focus:0';Start-Sleep -Milliseconds 700
 $sp=@(SpacesState);Check 'focusing Alpha expands it and parks Beta' ($sp[0].collapsed -eq 'false' -and $sp[1].collapsed -eq 'true') "alpha=$($sp[0].collapsed) beta=$($sp[1].collapsed)"
 $idxA2=(@(Tabs)|?{$_.id -eq '2'}).tab;Cmd "select:$idxA2";Start-Sleep -Milliseconds 700
 Check 'a tab of the focused space is selected' ((ActiveId) -eq 2) "active=$(ActiveId)"
 Cmd 'space-focus:1';Start-Sleep -Milliseconds 700
 $sp=@(SpacesState);Check 'focusing Beta expands it, parks Alpha and shows a Beta tab' ($sp[1].collapsed -eq 'false' -and $sp[0].collapsed -eq 'true' -and (Tab (ActiveId)).space -eq '1') "active=$(ActiveId)"
 Cmd 'space-focus:0';Start-Sleep -Milliseconds 700
 Check 'focusing Alpha again brings back the tab last used in it' ((ActiveId) -eq 2) "active=$(ActiveId)"
 Cmd 'space-all';Start-Sleep -Milliseconds 500
 $sp=@(SpacesState);Check 'show all spaces opens every space' ($sp[0].collapsed -eq 'false' -and $sp[1].collapsed -eq 'false') "alpha=$($sp[0].collapsed) beta=$($sp[1].collapsed)"
 # Park Beta and watch the real sweeps: its tabs sleep and are discarded after the short parked delay; nothing else is touched.
 Cmd 'space-focus:0';$start=Get-Date;$beta=@('3','4');$gone=$false;$sleptFirst=$null
 while(((Get-Date)-$start).TotalSeconds -lt 150){$t=@(Tabs);$d=@($t|?{$beta -contains $_.id -and $_.discarded -eq 'true'});if(!$sleptFirst -and @($t|?{$beta -contains $_.id -and ($_.sleeping -eq 'true' -or $_.discarded -eq 'true')}).Count -gt 0){$sleptFirst=((Get-Date)-$start).TotalSeconds};if($d.Count -ge 2){$gone=$true;break};Start-Sleep -Seconds 3}
 $t=@(Tabs)
 Check 'the parked space''s tabs go to sleep and are discarded within about a minute (ordinary delays are 5 and 30 minutes)' ($gone -and $sleptFirst -lt 90) "firstAsleepAfter=$([int]$sleptFirst)s discarded=$(@($t|?{$beta -contains $_.id -and $_.discarded -eq 'true'}).Count)"
 Check 'the focused space''s other tab, the free tab and the active tab are untouched' ((Tab 1).discarded -eq 'false' -and (Tab 1).sleeping -ne 'true' -and (Tab 5).discarded -eq 'false' -and (Tab 5).sleeping -ne 'true' -and (Tab 2).discarded -eq 'false') "t1=$((Tab 1).discarded)/$((Tab 1).sleeping) t5=$((Tab 5).discarded)/$((Tab 5).sleeping) t2=$((Tab 2).discarded)"
 Cmd 'space-focus:1';Start-Sleep 5
 $titles=(Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue)[0]
 Check 'focusing the parked space revives a tab with its page' ((Tab (ActiveId)).space -eq '1' -and (Tab (ActiveId)).discarded -eq 'false') "active=$(ActiveId) discarded=$((Tab (ActiveId)).discarded)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $gate.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback fixture, parked-space test delay 20 s.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
