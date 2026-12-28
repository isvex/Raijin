[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native request attribution (audit item 6). Owned loopback pages load an ad URL from a nested frame (same-site and cross-site),
# through a redirect, from a dedicated worker, by fetch, XHR and as an image. The server records every request for the ad\n# path with its case name; the oracle is the exact server observation: nothing may arrive while the filter is active, and the
# same requests must arrive once the site is paused (a positive control proving the fixture reaches the origin). Normal and
# private windows. Owned windows/data and loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
# The cookie switch (ADR 0072) makes Chromium's tracking protection and storage partitioning stall http loopback cross-site test frames, which hides what this suite checks (found by disabling them one by one; real https embeds are unaffected, see Measure-EmbedCompat). The ThirdPartyCookies suite covers the switch with the real defaults. Test-only environment variable, removed at the end.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--disable-features=TrackingProtection3pcd,ThirdPartyStoragePartitioning'
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativePrivWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativePrivWin {
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-privacy-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d)
 [IO.File]::WriteAllText((Join-Path $d native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`n");$d}
function Start-Owned($data,[switch]$Private){
 $a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$a+='--private'}
 $p=Start-Process $NativeExe -ArgumentList $a -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Tools($o){Cmd $o 'state';Parse (Get-Content (Join-Path $o.data native-tools-state.txt))[0]}
function Prefs($o){Cmd $o 'state';Parse ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim())}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Dialog($o,$title){for($i=0;$i -lt 40;$i++){$d=[NativePrivWin]::FindWindowW('#32770',$title);if($d -ne 0){$pid2=0;[void][NativePrivWin]::GetWindowThreadProcessId($d,[ref]$pid2);if($pid2 -eq $o.p.Id){return $d}};Start-Sleep -Milliseconds 150};throw "Owned dialog '$title' not found."}
function Click($d,$id){[void][NativePrivWin]::SendMessageW([NativePrivWin]::GetDlgItem($d,$id),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300}
function Text($d,$id){$s=New-Object Text.StringBuilder 256;[void][NativePrivWin]::GetWindowTextW([NativePrivWin]::GetDlgItem($d,$id),$s,256);$s.ToString()}
function Wait-Clear($o,$kinds){for($i=0;$i -lt 40;$i++){$t=(Tools $o).clearData;if($t -like "cleared:${kinds}:*" -or $t -like "failed:*"){return $t};Start-Sleep -Milliseconds 250};(Tools $o).clearData}
$port=Free-Port;$hits=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-attribution-hits-'+[guid]::NewGuid().ToString('N')+'.txt')
$server=Start-Job -ArgumentList $port,$hits -ScriptBlock{param($port,$hits);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$l2=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Parse('127.0.0.2'),$port);$l2.Start();$end=(Get-Date).AddMinutes(9);try{while((Get-Date) -lt $end){$lx=if($l.Pending()){$l}elseif($l2.Pending()){$l2}else{$null};if(!$lx){Start-Sleep -Milliseconds 20;continue};$c=$lx.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$hostName='';while($h=$r.ReadLine()){if($h -match '^Host:\s*(.*)'){$hostName=$Matches[1]}};$path=($line -split ' ')[1];$extra='';$status='200 OK';$type='text/html';$origin="http://127.0.0.1:$port"
 if($path -like '/ads?client=*'){for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($hits,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(("$hostName$path")+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}};$type='application/javascript';$body='/* ad */'}
 elseif($path -eq '/f-same'){$body="<!doctype html><title>frame</title><script src='/ads?client=frame-same'></script>"}
 elseif($path -eq '/f-cross'){$body="<!doctype html><title>frame</title><script src='http://127.0.0.1:$port/ads?client=frame-cross'></script>"}
 elseif($path -eq '/f-nested'){$body="<!doctype html><title>frame</title><iframe src='http://127.0.0.2:$port/f-same'></iframe>"}
 elseif($path -eq '/r'){$status='302 Found';$extra="Location: /ads?client=redirect`r`n";$body=''}
 elseif($path -eq '/w.js'){$type='application/javascript';$body="try{importScripts('/ads?client=worker-import')}catch(e){};fetch('/ads?client=worker-fetch').catch(()=>{});"}
 elseif($path -eq '/p-frame'){$body="<!doctype html><title>attr:frame</title><iframe src='/f-same'></iframe><iframe src='http://127.0.0.2:$port/f-cross'></iframe><iframe src='/f-nested'></iframe>"}
 elseif($path -eq '/f-nested-same'){$body="<!doctype html><title>frame</title><iframe src='/f-same'></iframe>"}
 elseif($path -eq '/p-frame-same'){$body="<!doctype html><title>attr:frame</title><iframe src='/f-same'></iframe><iframe src='/f-nested-same'></iframe>"}
 elseif($path -eq '/p-redirect'){$body="<!doctype html><title>attr:redirect</title><script src='/r'></script>"}
 elseif($path -eq '/p-worker'){$body="<!doctype html><title>attr:worker</title><script>new Worker('/w.js')</script>"}
 elseif($path -eq '/p-fetch'){$body="<!doctype html><title>attr:fetch</title><script>fetch('/ads?client=fetch').catch(()=>{});var x=new XMLHttpRequest();x.open('GET','/ads?client=xhr');x.send();</script><img src='/ads?client=image'>"}
 else{$body='<!doctype html><title>attr:home</title>'}
 $b=[Text.Encoding]::UTF8.GetBytes($body);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: $type`r`n${extra}Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);if($b.Length){$s.Write($b,0,$b.Length)}}catch{}finally{$c.Dispose()}}}finally{$l.Stop();$l2.Stop()}}
# Every case is recorded before the run fails, so one finding never hides the others.
function Probe($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value})}
function CaseHits([string[]]$names){if(!(Test-Path $hits)){return @{}};$m=@{};foreach($l in Get-Content $hits){$n=($l -split 'client=')[1];if($n -in $names){$m[$n]=1+[int]$m[$n]}};$m}
# Private windows run on default settings (HTTPS-first and the public-HTTP warning stay on), so a second loopback host would
# open the warning and stall the page; their frame cases use same-host frames. Cross-site frames are covered in normal windows.
$cases=[ordered]@{
 'p-frame'=@('frame-same','frame-cross');
 'p-nested'=@('frame-same');
 'p-redirect'=@('redirect');
 'p-worker'=@('worker-import','worker-fetch');
 'p-fetch'=@('fetch','xhr','image')}
$privateCases=[ordered]@{
 'p-frame-same'=@('frame-same');
 'p-redirect'=@('redirect');
 'p-worker'=@('worker-import','worker-fetch');
 'p-fetch'=@('fetch','xhr','image')}
try{
 $site="http://127.0.0.1:$port";$report=@()
 foreach($private in $false,$true){
  $label=if($private){'private'}else{'normal'}
  $o=if($private){Start-Owned (New-Data) -Private}else{Start-Owned (New-Data)}
  $set=if($private){$privateCases}else{$cases}
  foreach($case in $set.Keys){
   $names=$set[$case];$page=if($case -eq 'p-nested'){'p-frame'}else{$case}
   $b0=CaseHits $names
   Cmd $o "navigate-active:$site/$page";Start-Sleep 4;$t=@(Tabs $o)
   $filtered=CaseHits $names;$leak=@($names|?{[int]$filtered[$_] -gt [int]$b0[$_]})
   Probe "$label ${case}: no ad request reaches the origin while filtering is active" ($leak.Count -eq 0) "leaked=$($leak -join ',') blocked=$($t[0].blocked)"
   Cmd $o 'pause-site:0';Start-Sleep 6;$t2=@(Tabs $o)
   $paused=CaseHits $names;$missing=@($names|?{[int]$paused[$_] -le [int]$filtered[$_]})
   Probe "$label ${case}: the same requests do arrive once the site is paused (positive control)" ($missing.Count -eq 0) "missing=$($missing -join ',') paused=$($t2[0].paused) blocked=$($t2[0].blocked)"
   Cmd $o 'pause-site:0';Start-Sleep 1   # resume
  }
  Stop-Owned $o
 }
 $bad=@($checks|?{!$_.success});if($bad.Count){throw ('Failed: '+(($bad|%{$_.name+' ('+$_.value+')'}) -join '; '))}
}catch{$failure=$_.Exception.Message;throw}finally{Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue;
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue;Remove-Item $hits -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and a loopback server only. Cases: same-site, cross-site and nested frames, redirect target, dedicated worker (importScripts and fetch), fetch, XHR and image. SharedWorker is a recorded separate limit. Exact server observation per case name; positive control by pausing the site. No external traffic.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success