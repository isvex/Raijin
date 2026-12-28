[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Sign-ins survive a full restart (session_cookies.rs), OWNED loopback site and disposable profiles only, no keystrokes.
# The site's /login sets a cookie without expiry ("until the browser closes", signing in without "Remember me") and one with a
# 30-day lifetime; /check reflects the Cookie header into the page title. Cases: closing the window (WM_CLOSE posted to the owned
# window) and closing the last tab keep both; with tab restore off the session-only cookie ends as before; a private window keeps
# nothing. The close must stay quick (the pass waits at most 1.5 s).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
if(-not('SignInWin' -as [type])){Add-Type -Namespace '' -Name SignInWin -MemberDefinition '[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint ms,out IntPtr result);'}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port
$server=[powershell]::Create().AddScript({param($l) while($true){try{$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000}catch{return};try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$cookie='';while(($h=$r.ReadLine()) -ne $null -and $h.Length -gt 0){if($h -like 'Cookie:*'){$cookie=$h.Substring(7).Trim()}}
 $path=($line -split ' ')[1];$extra=''
 if($path -eq '/login'){$extra="Set-Cookie: sessiononly=abc123; Path=/; HttpOnly`r`nSet-Cookie: remembered=def456; Path=/; Max-Age=2592000; HttpOnly`r`n";$body='<title>LOGGED-IN</title>'}else{$body="<title>CHECK:$cookie</title>"}
 $b=[Text.Encoding]::UTF8.GetBytes($body);$head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`n$($extra)Content-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length);$s.Write($b,0,$b.Length)}finally{$c.Close()}}}).AddArgument($l);$null=$server.BeginInvoke()
$base="http://127.0.0.1:$port"
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$roots=[Collections.Generic.List[string]]::new();$script:p=$null;$script:data=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$r=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-signedin-'+[guid]::NewGuid().ToString('N'));$roots.Add($r);$d=Join-Path $r data;[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data,[string[]]$extra){$script:data=$data;$script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file')+@($extra|Where-Object{$_})) -PassThru;if((Wait-Window $script:p 30) -eq [IntPtr]::Zero){throw 'No window'};for($i=0;$i -lt 60;$i++){Start-Sleep -Milliseconds 250;try{Send-NativeCommand $script:p $data 'state';break}catch{}};Start-Sleep 2}
# Waits until the check page has loaded (its title starts with CHECK:), up to 15 s, instead of a fixed pause.
function Cookies{Send-NativeCommand $script:p $script:data "navigate-active:$base/check";$c=$null
 for($i=0;$i -lt 30 -and !$c;$i++){Start-Sleep -Milliseconds 500;Send-NativeCommand $script:p $script:data 'state';Start-Sleep -Milliseconds 200;$t=((Get-Content (Join-Path $script:data native-tools-state.txt) -TotalCount 1) -split 'titles=',2)[1];$c=($t -split '\|'|Where-Object{$_ -like 'CHECK:*'}|Select-Object -First 1)};$c}
function Sign-In{Send-NativeCommand $script:p $script:data "navigate-active:$base/login";for($i=0;$i -lt 30;$i++){Start-Sleep -Milliseconds 500;Send-NativeCommand $script:p $script:data 'state';Start-Sleep -Milliseconds 200;if(((Get-Content (Join-Path $script:data native-tools-state.txt) -TotalCount 1) -split 'titles=',2)[1] -match 'LOGGED-IN'){return}}}
# 'shutdown' plays what Windows does when it shuts down, restarts or signs out: WM_QUERYENDSESSION and WM_ENDSESSION to this owned
# window (no WM_CLOSE), then every process of this test profile, the engine included, is ended at once.
function Close-Owned($how){$clock=[Diagnostics.Stopwatch]::StartNew();$script:p.Refresh();$h=$script:p.MainWindowHandle;$r=[IntPtr]::Zero
 if($how -eq 'window'){[void][SignInWin]::PostMessage($h,0x0010,[IntPtr]::Zero,[IntPtr]::Zero)}
 elseif($how -eq 'shutdown'){$engine=@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' AND ParentProcessId=$($script:p.Id)"|ForEach-Object{Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue});if(!$engine.Count){throw 'No engine process to watch.'};[void]$engine[0].Handle;$clock.Restart();[void][SignInWin]::SendMessageTimeout($h,0x0011,[IntPtr]::Zero,[IntPtr]::Zero,2,10000,[ref]$r);[void][SignInWin]::SendMessageTimeout($h,0x0016,[IntPtr]1,[IntPtr]::Zero,2,10000,[ref]$r)
  $ms=$clock.ElapsedMilliseconds;$script:engineAtEnd=@($engine|Where-Object{$_ -and !$_.HasExited}).Count;$dir=Split-Path $script:data;Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($dir)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}
  Start-Sleep 1;return @{exited=$true;ms=$ms}}
 else{[IO.File]::WriteAllText((Join-Path $script:data "native-commands-$($script:p.Id).txt"),'close:0')}
 $exited=$script:p.WaitForExit(15000);$ms=$clock.ElapsedMilliseconds;$dir=Split-Path $script:data
 for($i=0;$i -lt 60 -and @(Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($dir)}).Count;$i++){Start-Sleep -Milliseconds 250};@{exited=$exited;ms=$ms}}
try{
 foreach($how in 'window','last tab','Windows shutdown'){
  $d=New-Data;Start-Owned $d;Sign-In;$before=Cookies
  Check "signed in before closing ($how)" ($before -match 'sessiononly=abc123' -and $before -match 'remembered=def456') $before
  $c=Close-Owned $(switch($how){'window'{'window'}'last tab'{'tab'}default{'shutdown'}})
  Check "closing ($how) stays quick" ($c.exited -and $c.ms -lt 4500) "exited=$($c.exited) ms=$($c.ms)"
  if($how -eq 'Windows shutdown'){Check 'the engine has finished saving when Raijin lets Windows continue' ($script:engineAtEnd -eq 0) "engine processes left=$script:engineAtEnd"}
  Start-Owned $d;$after=Cookies;Stop-NativeFixture $script:p $d
  Check "after a full restart the 'until the browser closes' sign-in is kept ($how)" ($after -match 'sessiononly=abc123') $after
  Check "after a full restart the remembered sign-in is kept ($how)" ($after -match 'remembered=def456') $after
 }
 # The kept sign-in's lifetime as the engine stored it (read from this owned profile's own debug endpoint after a restart): ~400 days.
 $d=New-Data;Start-Owned $d;Sign-In;[void](Cookies);[void](Close-Owned 'window')
 $dbg=9400+(Get-Random -Maximum 400);$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg";try{Start-Owned $d}finally{Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue}
 [void](Cookies);$t=$null;for($i=0;$i -lt 20 -and !$t;$i++){try{$t=@((Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 3)|Where-Object type -eq 'page')[0]}catch{Start-Sleep -Milliseconds 500}}
 $ws=New-Object Net.WebSockets.ClientWebSocket;[void]$ws.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$cid=0
 $all=(Cdp $ws ([ref]$cid) 'Network.getCookies' @{urls=@("$base/")}).result.cookies;try{$ws.Dispose()}catch{};Stop-NativeFixture $script:p $d
 $kept=@($all|Where-Object name -eq 'sessiononly')[0];$days=if($kept -and $kept.expires -gt 0){([DateTimeOffset]::FromUnixTimeSeconds([long]$kept.expires)-[DateTimeOffset]::UtcNow).TotalDays}else{-1}
 Check 'a kept sign-in lasts about 400 days (the longest the engine allows)' ($days -gt 398 -and $days -le 400.1) ("days left={0:N2}" -f $days)
 # Tab restore off: the person chose not to continue where they left off, so a session-only sign-in ends with the browser (as before).
 $d=New-Data
 [IO.File]::WriteAllText((Join-Path $d native-preferences.v1),"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`n")
 Start-Owned $d;Sign-In;$before=Cookies;[void](Close-Owned 'window');Start-Owned $d;$after=Cookies;Stop-NativeFixture $script:p $d
 Check 'with tab restore off a session-only sign-in ends with the browser; the remembered one stays' ($before -match 'sessiononly' -and $after -notmatch 'sessiononly' -and $after -match 'remembered=def456') "before=$before after=$after"
 # Private windows keep nothing after they close.
 $d=New-Data;Start-Owned $d @('--inprivate');Sign-In;$before=Cookies;[void](Close-Owned 'window');Start-Owned $d @('--inprivate');$after=Cookies;Stop-NativeFixture $script:p $d
 Check 'a private window keeps no sign-in after it closes' ($before -match 'sessiononly' -and $after -notmatch 'sessiononly|remembered') "before=$before after=$after"
}catch{$failure=$_.Exception.Message}finally{
 try{if($script:p -and !$script:p.HasExited){Stop-NativeFixture $script:p $script:data}}catch{}
 foreach($r in $roots){Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($r)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}}
 $l.Stop();$server.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned loopback site, disposable profiles, window messages to owned windows only; no personal profile or real site sign-in.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
if($failure){throw $failure}
