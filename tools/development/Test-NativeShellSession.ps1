[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native "Continue where I left off" in owned data folders: save on exit, lazy restore, independent windows,
# private-window exclusion and the restore preference. No global input; shutdown messages go only to verified owned windows.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-session-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data,[int]$debug=0,[switch]$Private){
 $old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;if($debug){$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"}
 $args=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$args+='--inprivate'}
 $p=Start-Process $NativeExe -ArgumentList $args -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{$m=@{};foreach($pair in $_ -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]@{pinned=$m.pinned -eq 'true';deferred=$m.deferred -eq 'true';active=$m.active -eq 'true'}})}
function State($o){Cmd $o 'state';$m=@{};foreach($pair in ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim() -split ';')){$k,$v=$pair -split '=',2;$m[$k]=$v};$m}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SessionShutdownWin {
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int processId);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint message, IntPtr w, IntPtr l);
}
"@
function Session-Window($browser) {
    $browser.p.Refresh()
    $window=$browser.p.MainWindowHandle
    $owner=0
    [void][SessionShutdownWin]::GetWindowThreadProcessId($window,[ref]$owner)
    if(!$window -or $owner -ne $browser.p.Id){throw 'Could not verify the owned session window.'}
    $window
}
function Session-Shutdown($browser) {
    $window=Session-Window $browser
    $result=[SessionShutdownWin]::SendMessageW($window,0x0011,[IntPtr]::Zero,[IntPtr]::Zero)
    if($result.ToInt64() -ne 1){throw 'The owned window refused simulated shutdown.'}
    [void][SessionShutdownWin]::SendMessageW($window,0x0016,[IntPtr]1,[IntPtr]::Zero)
    if(!$browser.p.WaitForExit(15000)){throw 'The owned window did not finish simulated shutdown.'}
    [void]$running.Remove($browser)
}
function Session-Close($browser,[switch]$Update) {
    $window=Session-Window $browser
    $reason=if($Update){[IntPtr]0x5241494A}else{[IntPtr]::Zero}
    [void][SessionShutdownWin]::SendMessageW($window,0x0010,$reason,[IntPtr]::Zero)
    if(!$browser.p.WaitForExit(15000)){throw 'The owned window did not close.'}
    [void]$running.Remove($browser)
}
function Kumo-State($browser) {
    Cmd $browser 'state'
    @(Get-Content (Join-Path $browser.data native-state.txt) | Where-Object {$_ -match '^(space=|tab=.*;space=0;)'})
}
function Wait-ForPageCommit($browser,$url) {
    $deadline=[DateTime]::UtcNow.AddSeconds(30)
    do {
        Cmd $browser 'state'
        $state=Get-Content (Join-Path $browser.data native-state.txt)
        if($state -match '^tab=.*;active=true;home=false;.*;loading=false;.*;navigation=([1-9]\d*);document=\1;'){return}
    } while([DateTime]::UtcNow -lt $deadline)
    throw "The fixture page did not commit before switching tabs: $url"
}
function Restored-Window($launcher) {
    for($i=0;$i -lt 30;$i++){
        $child=Get-CimInstance Win32_Process -Filter "ParentProcessId = $($launcher.p.Id)" |
            Where-Object {$_.ExecutablePath -eq $NativeExe -and $_.CommandLine -match '--session-window=1(?:\s|$)'} |
            Select-Object -First 1
        if($child){
            $owned=@{p=(Get-Process -Id $child.ProcessId);data=$launcher.data}
            $running.Add($owned)
            return $owned
        }
        Start-Sleep -Milliseconds 200
    }
    throw 'The browser did not start the saved second window.'
}
function Pages($debug){@((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 3)|?{$_.type -eq 'page'})}
function Session($data){$f=Join-Path $data native-session.v1;if(Test-Path $f){[IO.File]::ReadAllText($f)}else{$null}}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(4);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Session $path</title><h1>$path</h1>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
try{
 $base="http://127.0.0.1:$port"
 # 1. A normal window saves its tabs, pins and selection when it closes.
 $data=New-Data;$o=Start-Owned $data
 [IO.File]::WriteAllText((Join-Path $data open.txt),"$base/a`n$base/b`n$base/c`n");Start-Sleep 4
 Cmd $o 'pin:2';Cmd $o 'select:2';Start-Sleep 1
 Check 'first normal window is the session owner' ((State $o).sessionPrimary -eq 'true') 'named mutex per data folder'
 Stop-Owned $o
 $text=Session $data;$lines=@($text -split "`n"|?{$_})
 Check 'closing saves four tabs with the pinned tab first and the selection' ($lines[0] -eq 'RaijinNativeSession=4' -and $lines.Count -eq 7 -and $lines[2] -like "tab`t1`t0`t100`t0`t$base/b`tSession /b" -and $lines[1] -eq "active`t2" -and $lines[3] -like "tab`t0`t0`t100`t0`t`t*" -and $lines[6] -match '^sha256\s[0-9a-f]{64}$') ($text -replace "`t",' | ')
 # 2. Relaunch restores them; only the selected tab loads until another is selected.
 $debug=Free-Port;$o=Start-Owned $data $debug
 Wait-ForPageCommit $o "$base/a"
 $t=@(Tabs $o)
 Check 'relaunch restores four tabs, pinned first, selection kept' ($t.Count -eq 4 -and $t[0].pinned -and $t[2].active) (($t|%{"p=$($_.pinned) d=$($_.deferred) a=$($_.active)"}) -join ', ')
 Check 'only the selected tab loads at startup' (@($t|?{$_.deferred}).Count -eq 3 -and !$t[2].deferred -and @(Pages $debug).Count -eq 1 -and (Pages $debug)[0].url -eq "$base/a") ((Pages $debug|%{$_.url}) -join ',')
 Cmd $o 'select:3'
 Wait-ForPageCommit $o "$base/c"
 $t=@(Tabs $o)
 Check 'selecting a restored tab loads its page' (!$t[3].deferred -and @(Pages $debug|?{$_.url -eq "$base/c"}).Count -eq 1) ((Pages $debug|%{$_.url}) -join ',')
 # 3. A newly opened window starts empty. Explicitly closing it keeps it closed.
 $second=Start-Owned $data
 $s=State $second;$t2=@(Tabs $second)
 Check 'second window opens one new tab and does not take the first window slot' ($s.sessionPrimary -eq 'false' -and $t2.Count -eq 1) "primary=$($s.sessionPrimary) tabs=$($t2.Count)"
 Session-Close $second
 Start-Sleep 11 # one sweep: the owner saves the new selection
 Check 'the owner window keeps saving while a second window comes and goes' ((Session $data) -match "active`t3") ((Session $data) -split "`n" | Select-Object -First 2)
 Stop-Owned $o
 # Restart the profile with both normal windows still open. The second has a Kumo with real loopback URLs.
 $multi=New-Data
 $first=Start-Owned $multi
 $second=Start-Owned $multi
 Cmd $second "navigate-active:$base/a"
 Wait-ForPageCommit $second "$base/a"
 Cmd $second 'space-new:0:1:Restart Kumo'
 Cmd $second 'space-tab:0'
 Cmd $second "navigate-active:$base/b"
 Wait-ForPageCommit $second "$base/b"
 Cmd $second 'select:0'
 Start-Sleep -Seconds 3
 Check 'the second window has two tabs in its own Kumo before restart' (@(Kumo-State $second).Count -eq 3) 'one group and two tabs'
 Session-Shutdown $second
 Session-Shutdown $first
 $secondaryPath=Join-Path $multi 'native-session-window-1.v1'
 $secondary=[IO.File]::ReadAllText($secondaryPath)
 $aUrl=[regex]::Escape("$base/a")
 $bUrl=[regex]::Escape("$base/b")
 Check 'Windows shutdown saves both URLs with the second window Kumo' ($secondary -match "tab`t0`t1`t100`t0`t$aUrl" -and $secondary -match "tab`t0`t1`t100`t0`t$bUrl") 'both URLs kept in slot 1'
 $first=Start-Owned $multi
 $second=Restored-Window $first
 $group=@(Kumo-State $second)
 Check 'relaunch restores both windows and reopens both tabs in the same Kumo' (@(Tabs $first).Count -eq 1 -and $group.Count -eq 3 -and $group[0] -match ';name=Restart Kumo$') 'first window separate; second has its original Kumo'
 Session-Close $second -Update
 Session-Close $first -Update
 $first=Start-Owned $multi
 $second=Restored-Window $first
 $rows=@(Kumo-State $second)
 # Failed once in a full run (2026-12-22), then 0 of 75 repeats: a failure records what the window reported and what was saved.
 Check 'closing windows for an update preserves the second window and Kumo' ($rows.Count -eq 3) $(if($rows.Count -eq 3){'second window and both grouped tabs'}else{'reported: '+($rows -join ' | ')+' saved: '+[IO.File]::ReadAllText($secondaryPath)})
 Session-Close $second
 Check 'explicitly closing the second window retires just its saved session' (!(Test-Path $secondaryPath) -and (Test-Path (Join-Path $multi native-session.v1))) 'first session remains'
 Stop-Owned $first

 # 4. Private windows never restore or save.
 $before=Session $data;$priv=Start-Owned $data -Private
 $s=State $priv;$tp=@(Tabs $priv)
 Check 'private window neither restores nor owns the session' ($s.private -eq 'true' -and $s.sessionPrimary -eq 'false' -and $tp.Count -eq 1) "primary=$($s.sessionPrimary) tabs=$($tp.Count)"
 Stop-Owned $priv
 Check 'private window leaves saved tabs unchanged' ((Session $data) -eq $before) 'byte-identical session file'
 # 5. Off: no restore, and saved tabs are deleted.
 $off=New-Data
 [IO.File]::WriteAllText((Join-Path $off native-preferences.v1),"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`n")
 [IO.File]::WriteAllText((Join-Path $off native-session.v1),"RaijinNativeSession=1`nactive`t0`ntab`t0`t$base/old`tOld`n")
 $o=Start-Owned $off;$t=@(Tabs $o);$s=State $o
 Check 'with the choice off nothing is restored' ($s.restoreSession -eq 'false' -and $t.Count -eq 1) "tabs=$($t.Count)"
 Start-Sleep 11
 Check 'with the choice off saved tabs are deleted' (!(Test-Path (Join-Path $off native-session.v1))) 'deleted at the first sweep'
 Stop-Owned $o
 # 6. A damaged session is ignored (a new tab opens) and replaced at exit.
 $bad=New-Data;[IO.File]::WriteAllText((Join-Path $bad native-session.v1),"RaijinNativeSession=1`nactive`t0`ntab`t0`tjavascript:alert(1)`tx`n")
 $o=Start-Owned $bad;$t=@(Tabs $o)
 Check 'a damaged session is ignored' ($t.Count -eq 1 -and !$t[0].deferred) "tabs=$($t.Count)"
 Stop-Owned $o
 Check 'a damaged session is replaced with the real one at exit' ((Session $bad) -like "RaijinNativeSession=4`nactive`t0`ntab`t0`t0`t100`t0`t`t*") ((Session $bad) -replace "`t",' | ')
 # 7. Reproduce the next startup after a process exits during restore.
 $interrupted=New-Data
 $original="RaijinNativeSession=1`nactive`t0`ntab`t0`t$base/interrupted`tOriginal`n"
 [IO.File]::WriteAllText((Join-Path $interrupted native-session.v1),$original)
 $marker=Join-Path $interrupted native-session-restoring
 [IO.File]::WriteAllText($marker,'')
 $priv=Start-Owned $interrupted -Private;Stop-Owned $priv
 Check 'private startup leaves the recovery marker and session alone' ((Test-Path $marker) -and (Session $interrupted) -ceq $original) 'original intact'
 $o=Start-Owned $interrupted;$t=@(Tabs $o)
 $archive=@(Get-ChildItem -LiteralPath $interrupted -Filter 'native-session-recovered-*.v1')
 Check 'interrupted restore opens fresh and archives the original session' ($t.Count -eq 1 -and $archive.Count -eq 1 -and [IO.File]::ReadAllText($archive[0].FullName) -ceq $original -and !(Test-Path $marker)) 'recovery archive'
 Stop-Owned $o
 Check 'closing the fresh window preserves its recovery archive' ((Session $interrupted) -notmatch '/interrupted' -and [IO.File]::ReadAllText($archive[0].FullName) -ceq $original) 'separate session and recovery file'
 # Keep the selected page short and local. The large background entries stay deferred.
 $large=New-Data
 $longUrl='https://fixture.invalid/'+('x'*(8192-'https://fixture.invalid/'.Length))
 $row="tab`t0`t0`t100`t0`t$longUrl`t"+('x'*512)+"`n"
 $largeFile=Join-Path $large native-session.v1
 [IO.File]::WriteAllText($largeFile,("RaijinNativeSession=3`nactive`t0`ntab`t0`t0`t100`t0`t$base/large`tLarge`n"+($row*499)))
 $o=Start-Owned $large;$t=@(Tabs $o)
 Check 'legacy session above 4 MiB restores all 500 tabs lazily' ($t.Count -eq 500 -and $t[0].active -and @($t|? deferred).Count -eq 499) $t.Count
 Stop-Owned $o
 $length=(Get-Item -LiteralPath $largeFile).Length
 Check 'large snapshot is rewritten within the checksummed limit' ((Session $large).StartsWith('RaijinNativeSession=4') -and $length -gt 4MB -and $length -le 5MB) $length
 $o=Start-Owned $large;$t=@(Tabs $o)
 Check 'large checksummed snapshot restores all 500 tabs on the next launch' ($t.Count -eq 500 -and $t[0].active -and @($t|? deferred).Count -eq 499) $t.Count
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned data folders and loopback pages; test commands and Win32 shutdown/close messages only to verified owned windows. No global input. The off state is seeded in preferences format 5.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
