[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native 0.9.60: (1) sites that are dark by their own design keep their look while website dark mode is on (a page with a
# dark background, one that only declares a dark colour scheme, and one that turns dark from script after loading, as
# Twitch does), while light pages are still darkened; (2) links handed to Raijin by Windows (as from Discord) reach a
# running window at once, including a burst of links and a link sent while the window starts, and invalid or private
# requests are refused. Owned windows, data and loopback pages only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-links-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
$server=Start-Job -ArgumentList $port,$work -ScriptBlock {
 param($port,$work)
 $pages=@{
  '/light'='<!doctype html><title>Light</title><body style="background:#fff;color:#000;margin:0;height:100vh">light page</body>'
  '/dark'='<!doctype html><title>Dark</title><body style="background:#111;color:#eee;margin:0;height:100vh">dark page</body>'
  '/blocks'='<!doctype html><title>Blocks</title><body style="margin:0"><div style="background:#111;color:#eee;height:100vh">dark wrapper</div></body>'
  '/header'='<!doctype html><title>Header</title><body style="margin:0"><header style="background:#14131a;color:#fff;height:45vh">dark header</header><main style="height:55vh;color:#000">white page with no background colour</main></body>'
  '/hero'='<!doctype html><title>Hero</title><body style="margin:0"><header style="height:120px;color:#000">white header</header><div style="background:#000;color:#fff;height:85vh">large black feature block</div></body>'
  '/scheme'='<!doctype html><title>Scheme</title><meta name="color-scheme" content="light dark"><body style="margin:0;height:100vh">follows the colour scheme</body>'
  '/verylate'='<!doctype html><title>Very late</title><body style="background:#fff;margin:0;height:100vh"><div id="app" style="height:100vh"></div><script>setTimeout(()=>{document.getElementById("app").style.background="#0e0e10";document.body.style.background="#0e0e10"},3000)</script></body>'
  '/late'='<!doctype html><title>Late</title><body style="background:#fff;margin:0;height:100vh"><div id="app" style="height:100vh"></div><script>setTimeout(()=>{document.getElementById("app").style.background="#0e0e10";document.body.style.background="#0e0e10"},600)</script></body>'
 }
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};while($r.ReadLine()){};$path=($request -split ' ')[1]
  $html=if($pages.ContainsKey($path)){$pages[$path]}else{"<!doctype html><title>$($path.Trim('/'))</title><body>link</body>"}
  $body=[Text.Encoding]::UTF8.GetBytes($html);$header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: $($body.Length)`r`nContent-Type: text/html`r`nConnection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Launch($data,[string[]]$extra=@()){$p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home')+$extra) -PassThru;$o=@{p=$p;data=$data};$running.Add($o);$o}
function Ready($o){for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state';return}catch{}};throw 'Owned window not ready.'}
function Close($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o);Start-Sleep 2}
function Urls($o){Cmd $o 'state';((Get-Content (Join-Path $o.data native-extensions-state.txt))|?{$_ -like 'urls=*'}) -replace '^urls=',''}
function Dark($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-dark-state.txt));$t=($l|?{$_ -like 'tab=0;*'});@{dark=($l[0] -match 'dark=true');override=($t -match 'override=true');native=($t -match 'native=true');white=($t -match 'backdrop=FFFFFF')}}
function Visit($o,$path,$wait=2500){Cmd $o "navigate-active:$base$path";[void](WaitUrl $o @("$base$path"));Start-Sleep -Milliseconds $wait;Dark $o} # settle time counts from the new address (a busy PC navigates later)
# A page that keeps its look is first shown darkened until its own colours are read; on a busy PC that answer comes later than any fixed wait.
function Keeps($o,$path,$wait=2500){$r=Visit $o $path $wait;for($i=0;$i -lt 40 -and ($r.override -or !$r.native);$i++){Start-Sleep -Milliseconds 250;$r=Dark $o};$r}
function WaitUrl($o,[string[]]$want){for($i=0;$i -lt 40;$i++){$u=Urls $o;if(@($want|?{$u -notlike "*$_*"}).Count -eq 0){return $u};Start-Sleep -Milliseconds 250};$u}
function Link($data,$url){Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--open-url',$url) -PassThru}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 # (1) Dark-by-design sites.
 $d=Join-Path $work 'dark';[void][IO.Directory]::CreateDirectory($d)
 [IO.File]::WriteAllText((Join-Path $d native-preferences.v1),"RaijinNativePreferences=9`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=Dark`ndarkFrom=20:00`nlightFrom=07:00`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`n",[Text.UTF8Encoding]::new($false))
 $o=Launch $d;Ready $o;Start-Sleep 2
 $r=Visit $o '/light';Check 'a light page is still darkened' ($r.dark -and $r.override -and !$r.native) ($r|ConvertTo-Json -Compress)
 $r=Visit $o '/header';Check 'a white page with a dark header and no background colour is still darkened' ($r.override -and !$r.native) ($r|ConvertTo-Json -Compress)
 $r=Visit $o '/hero';Check 'a white page led by a large black block is still darkened' ($r.override -and !$r.native) ($r|ConvertTo-Json -Compress)
 $r=Keeps $o '/dark';Check 'a page with its own dark background keeps its look' (!$r.override -and $r.native -and !$r.white) ($r|ConvertTo-Json -Compress)
 $r=Keeps $o '/blocks';Check 'dark blocks over an unpainted page are left alone on white' (!$r.override -and $r.native -and $r.white) ($r|ConvertTo-Json -Compress)
 $r=Keeps $o '/scheme';Check 'a page that follows the dark colour scheme keeps its look' (!$r.override -and $r.native) ($r|ConvertTo-Json -Compress)
 $r=Keeps $o '/late' 4000;Check 'a page that turns dark from script after loading (as Twitch) is left alone' (!$r.override -and $r.native) ($r|ConvertTo-Json -Compress)
 $r=Keeps $o '/verylate' 6000;Check 'a page that turns dark three seconds after loading (a slow page or PC) is left alone' (!$r.override -and $r.native) ($r|ConvertTo-Json -Compress)
 $r=Visit $o '/light';Check 'the next light page is darkened again' ($r.override -and !$r.native) ($r|ConvertTo-Json -Compress)
 Close $o
 # (2) Links from other apps.
 $n=Join-Path $work 'links';[void][IO.Directory]::CreateDirectory($n);$o=Launch $n;Ready $o;Start-Sleep 2
 $b=Link $n "$base/one";$exited=$b.WaitForExit(8000);$u=WaitUrl $o @("$base/one")
 Check 'a link handed over by Windows opens in the running window at once' ($exited -and $b.ExitCode -eq 0 -and $u -like "*$base/one*") "exit=$($b.ExitCode) urls=$u"
 $burst=@(2..6|%{Link $n "$base/burst$_"});$ok=@($burst|?{$_.WaitForExit(15000) -and $_.ExitCode -eq 0}).Count;$u=WaitUrl $o @(2..6|%{"$base/burst$_"});$got=@(2..6|?{$u -like "*$base/burst$_*"}).Count
 Check 'five links clicked at once all open, none dropped' ($ok -eq 5 -and $got -eq 5) "forwarded=$ok opened=$got"
 Close $o
 $c=Link $n "$base/cold";$co=@{p=$c;data=$n};$running.Add($co);Start-Sleep -Milliseconds 300;$late=Link $n "$base/starting"
 Ready $co;$lateExited=$late.WaitForExit(15000);$u=WaitUrl $co @("$base/cold","$base/starting")
 $lateIn=$u -like "*$base/starting*";if(!$lateIn -and !$late.HasExited){$lo=@{p=$late;data=$n};$running.Add($lo);Ready $lo;$lateIn=(Urls $lo) -like "*$base/starting*"}
 Check 'with no window running the link opens a new window, and a link sent while it starts still opens' ($u -like "*$base/cold*" -and $lateIn) "urls=$u lateExit=$lateExited"
 foreach($bad in @(@('--open-url','javascript:alert(1)'),@('--private','--open-url',"$base/x"),@('--open-url','"https://exa mple.com"'))){
  $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+(Join-Path $work 'refused')+'"'),'--test-open-file','--test-eager-home')+$bad) -PassThru
  Check "an invalid or private link request is refused ($($bad -join ' '))" ($p.WaitForExit(8000) -and $p.ExitCode -eq 2) "exit=$($p.ExitCode)"}
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)};Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data, loopback pages standing in for dark-by-design sites (Twitch itself not loaded) and links handed over through the same command-line path Windows uses (default-browser registration is not part of the native build yet).'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
