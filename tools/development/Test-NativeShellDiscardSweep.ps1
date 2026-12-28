[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The real 10 s sweep (not the `discard:` shortcut) with a 25 s test threshold (fault-injection builds read RAIJIN_TEST_DISCARD_SECS): hidden clean tabs are discarded by
# themselves, one per sweep, longest hidden first; the active tab, a pinned tab and a tab holding unsent input are left alone; a discarded tab survives closing and reopening
# the browser (restored from the saved session, loads on selection); closing a discarded tab and loading a second page in a revived one work. Owned disposable profile, loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$pages=@{}
foreach($n in 1..4){$pages["/c$n"]="<!doctype html><title>CLEAN$n</title><p>clean page $n</p>"}
$pages['/dirty']='<!doctype html><title>DIRTY</title><input id=i value=""><script>addEventListener("load",()=>{document.getElementById("i").value="unsent draft"})</script>'
$pages['/pinned']='<!doctype html><title>PINNED</title><p>pinned</p>'
$pages['/last']='<!doctype html><title>LAST</title><p>the active page</p>'
$port=Free-Port;$gate=[Net.HttpListener]::new();$gate.Prefixes.Add("http://127.0.0.1:$port/");$gate.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($l,$pg)while($l.IsListening){try{$x=$l.GetContext();$b=[Text.Encoding]::UTF8.GetBytes($(if($pg.ContainsKey($x.Request.Url.AbsolutePath)){$pg[$x.Request.Url.AbsolutePath]}else{'<title>x</title>'}));$x.Response.ContentType='text/html; charset=utf-8';$x.Response.AddHeader('Cache-Control','no-store');$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($gate).AddArgument($pages);[void]$ps.BeginInvoke()
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-discard-sweep-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Tabs{Cmd 'state';Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab=\d+;'}|%{$f=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$f[$k]=$v};[pscustomobject]$f}}
function Idx($id){@(Tabs)|?{$_.id -eq "$id"}|%{[int]$_.tab}}
function Tab($id){@(Tabs)|?{$_.id -eq "$id"}|Select-Object -First 1}
function Titles{Cmd 'state';(Get-Content (Join-Path $data native-tools-state.txt))[0]}
function Wait-Title($pattern,[int]$sec=15){for($i=0;$i -lt $sec*4;$i++){$t=Titles;if($t -match $pattern){return $t};Start-Sleep -Milliseconds 250};Titles}
function Open($path){Cmd 'new-tab';Start-Sleep -Milliseconds 800;Cmd "navigate-active:http://127.0.0.1:$port$path";Start-Sleep 2}
function Launch{$env:RAIJIN_TEST_DISCARD_SECS='25';$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;Remove-Item Env:RAIJIN_TEST_DISCARD_SECS;for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}}
try{
 Launch
 Cmd "navigate-active:http://127.0.0.1:$port/c1";Start-Sleep 2
 foreach($path in '/c2','/dirty','/pinned','/c3','/last'){Open $path}
 Cmd 'pin:3'  # tab id 4 is the pinned page (ids: 1 c1, 2 c2, 3 dirty, 4 pinned, 5 c3, 6 last)
 Check 'six tabs are open, the last one active' ((@(Tabs)).Count -eq 6 -and (Tab 6).active -eq 'True') "tabs=$((@(Tabs)).Count)"
 $first=$null;$seen=@();$deadline=(Get-Date).AddSeconds(150)
 while((Get-Date) -lt $deadline){$d=@(@(Tabs)|?{$_.discarded -eq 'true'}|%{$_.id});if($d.Count -gt 0 -and !$first){$first=Get-Date;$firstSet=$d};if($d.Count -ge 3){break};Start-Sleep -Seconds 3}
 $d=@(@(Tabs)|?{$_.discarded -eq 'true'}|%{[int]$_.id})|Sort-Object
 Check 'the sweep discards the hidden clean tabs by itself, longest hidden first (tabs 1, 2 and 5)' (($d -join ',') -eq '1,2,5') "discarded=$($d -join ',')"
 Check 'it discards one per sweep, not all at once' ($firstSet.Count -eq 1) "first sweep discarded $($firstSet.Count)"
 Start-Sleep 35
 Check 'the tab with unsent input, the pinned tab and the active tab are never discarded' ((Tab 3).discarded -eq 'false' -and (Tab 4).discarded -eq 'false' -and (Tab 6).discarded -eq 'false') "dirty=$((Tab 3).discarded) pinned=$((Tab 4).discarded) active=$((Tab 6).discarded)"
 Cmd "select:$(Idx 2)";[void](Wait-Title 'CLEAN2' 15);Start-Sleep 1
 Check 'a discarded tab revives when selected' ((Tab 2).discarded -eq 'false' -and (Titles) -match 'CLEAN2') (Titles)
 Cmd "navigate-active:http://127.0.0.1:$port/c4";$t=Wait-Title 'CLEAN4' 15
 Check 'a revived tab navigates normally' ($t -match 'CLEAN4') $t
 Cmd "close:$(Idx 1)";Start-Sleep 2
 Check 'closing a discarded tab works' (-not (Tab 1) -and (Tab 5).discarded -eq 'true') "tab1=$((Tab 1) -ne $null) tab5discarded=$((Tab 5).discarded)"
 # Close the browser and open it again on the same profile: the discarded tab (5) comes back from the session without loading until selected.
 Start-Sleep 11;Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)
 Launch
 $t=@(Tabs);$five=$t|?{$_.deferred -eq 'true'}
 Check 'after a restart the saved tabs come back, the background ones not loaded yet' ($t.Count -ge 4 -and @($five).Count -ge 1) "tabs=$($t.Count) deferred=$(@($five).Count)"
 $idx=@(Tabs)|?{$_.deferred -eq 'true'}|Select-Object -First 1
 Cmd "select:$($idx.tab)";Start-Sleep 4;$title=Titles
 Check 'a restored tab loads when selected' ($title -match 'CLEAN3|DIRTY|PINNED|CLEAN2|CLEAN4') $title
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $gate.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback fixture, test threshold 25 s.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
