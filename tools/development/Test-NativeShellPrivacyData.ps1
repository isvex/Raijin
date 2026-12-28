[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native site pause, clear browsing data and passwords dialog (0.9.45+). A loopback page loads a script whose address
# matches a generic rule of the bundled list (/ads?client=): blocked normally, reaching the loopback server only while
# the site is paused. Cookies are set and checked by the same server. Owned windows/data only; the
# dialogs are driven with BM_CLICK on their own controls.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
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
# Reads until the result is there (a busy PC loads a page later than any fixed wait), then the caller asserts on what was read last.
function Until([scriptblock]$read,[scriptblock]$ok,[int]$seconds=20){$end=(Get-Date).AddSeconds($seconds);do{$v=& $read;if(& $ok $v){break};Start-Sleep -Milliseconds 250}while((Get-Date) -lt $end);$v}
function Title($o,$like,[int]$seconds=20){Until {(Tools $o).titles} {param($v) $v -like $like} $seconds}
$port=Free-Port;$hits=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-privacy-hits-'+[guid]::NewGuid().ToString('N')+'.txt')
$server=Start-Job -ArgumentList $port,$hits -ScriptBlock{param($port,$hits);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$cookie='';$hostName='';while($h=$r.ReadLine()){if($h -match '^Cookie:\s*(.*)'){$cookie=$Matches[1]};if($h -match '^Host:\s*(.*)'){$hostName=$Matches[1]}};$path=($line -split ' ')[1];$extra=''
 if($path -like '/ads?client=*'){for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($hits,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(("$hostName$path")+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}};$type='application/javascript';$body='/* test */'}
 elseif($path -eq '/set'){$extra="Set-Cookie: raijin=1; Path=/`r`n";$type='text/html';$body='<!doctype html><title>set</title>'}
 elseif($path -eq '/check'){$type='text/html';$body="<!doctype html><title>cookie=$(if($cookie -match 'raijin=1'){'yes'}else{'no'})</title>"}
 else{$type='text/html';$body="<!doctype html><title>Privacy page</title><script src='http://127.0.0.1:$port/ads?client=raijin-test'></script><h1>page</h1>"}
 $b=[Text.Encoding]::UTF8.GetBytes($body);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`n${extra}Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
function Hits{if(Test-Path $hits){@(Get-Content $hits).Count}else{0}}
try{
 $site="http://127.0.0.1:$port"
 $data=New-Data;$o=Start-Owned $data
 Cmd $o "navigate-active:$site/page";$t=@(Until {Tabs $o} {param($v) [int]@($v)[0].blocked -ge 1});Start-Sleep 1
 Check 'a known ad script is blocked and counted for the page' ([int]$t[0].blocked -ge 1 -and (Hits) -eq 0 -and $t[0].paused -eq 'false') "blocked=$($t[0].blocked) hits=$(Hits)"
 Cmd $o 'pause-site:0';$t=@(Until {Tabs $o} {param($v) @($v)[0].paused -eq 'true' -and (Hits) -ge 1})
 Check 'pausing the site reloads it without blocking' ($t[0].paused -eq 'true' -and $t[0].blocked -eq '0' -and (Hits) -ge 1) "blocked=$($t[0].blocked) hits=$(Hits)"
 $before=Hits;Cmd $o 'pause-site:0';$t=@(Until {Tabs $o} {param($v) @($v)[0].paused -eq 'false' -and [int]@($v)[0].blocked -ge 1});Start-Sleep 1
 Check 'resuming blocks again' ($t[0].paused -eq 'false' -and [int]$t[0].blocked -ge 1 -and (Hits) -eq $before) "blocked=$($t[0].blocked) hits=$(Hits)"
 # Clear browsing data: cookies, history, passwords.
 Cmd $o "navigate-active:$site/set";[void](Title $o 'set');Cmd $o "navigate-active:$site/check";$had=Title $o 'cookie=*'
 $r=Cmd $o 'clear-data:128';$res=Wait-Clear $o 128;Cmd $o "navigate-active:$site/check";$now=Title $o 'cookie=no'
 Check 'clearing cookies and site storage signs the page out' ($had -eq 'cookie=yes' -and $res -eq 'cleared:128:0' -and $now -eq 'cookie=no') "before=$had result=$res after=$now"
 Cmd $o 'clear-data:4096';$res=Wait-Clear $o 4096;$lib=Parse ((Get-Content (Join-Path $data native-library-state.txt))[0])
 Check 'clearing history also clears Raijin history' ($res -eq 'cleared:4096:0' -and $lib.history -eq '0' -and [IO.File]::ReadAllText((Join-Path $data native-history.v1)) -eq "RaijinNativeHistory=2`n") "result=$res history=$($lib.history)"
 Cmd $o 'clear-data:2048';$res=Wait-Clear $o 2048
 Check 'saved passwords can be deleted through the engine' ($res -eq 'cleared:2048:0') $res
 # The dialogs.
 Cmd $o 'privacy-dialog:clear';$d=Dialog $o 'Clear browsing data';Click $d 601;Click $d 1
 Check 'clearing with nothing selected asks for a category' ([NativePrivWin]::IsWindow($d) -and (Text $d 609) -eq 'Select at least one category.') (Text $d 609)
 Click $d 2
 Cmd $o 'privacy-dialog:passwords';$d=Dialog $o 'Passwords & autofill';Click $d 611;Click $d 2;$p=Prefs $o # The command channel waits while a modal dialog is open
 $saved=[IO.File]::ReadAllText((Join-Path $data native-preferences.v1))
 Check 'the passwords dialog applies and saves the save-passwords choice' ($p.savePasswords -eq 'false' -and $saved -match "savePasswords=false`n") "savePasswords=$($p.savePasswords)"
 Stop-Owned $o
 $pv=Start-Owned (New-Data) -Private;Cmd $pv 'privacy-dialog:passwords';$d=Dialog $pv 'Passwords & autofill'
 Check 'private windows cannot turn on saving or delete passwords' (![NativePrivWin]::IsWindowEnabled([NativePrivWin]::GetDlgItem($d,611)) -and ![NativePrivWin]::IsWindowVisible([NativePrivWin]::GetDlgItem($d,614))) 'disabled and hidden'
 Click $d 2;Stop-Owned $pv
 foreach ($fault in 'create','attach','persistent-attach') {
  $o=Start-Owned (New-Data)
  $before=Hits
  Cmd $o "response-fault:$fault`nnavigate-active:$site/page"
  for ($i=0; $i -lt 40; $i++) {
   $o.p.Refresh()
   $title = if ($fault -eq 'persistent-attach') { '*Request protection failed*' } else { '*Privacy page*' }
   if ($o.p.MainWindowTitle -like $title) { break }
   Start-Sleep -Milliseconds 150
  }
  $t=Tabs $o
  if ($fault -eq 'persistent-attach') {
   # The view closes on a delay after Stop (request_filter::CLOSE_DELAY_MS); a request released at
   # Close would arrive then, so measure the origin after that window, not at the first failure title.
   Start-Sleep -Milliseconds 1500;$failedHits=Hits
   Check 'persistent response failure closes the view and reports possible exposure without counting a block' ($o.p.MainWindowTitle -like '*Request protection failed*' -and $t[0].blocked -eq '0') "blocked=$($t[0].blocked) originArrivalsDuringFailure=$($failedHits-$before) title=$($o.p.MainWindowTitle)"
   Check 'persistent response failure keeps the held request from reaching the origin' ($failedHits -eq $before) "originArrivalsDuringFailure=$($failedHits-$before)"
   Cmd $o "navigate-active:$site/page";$t=@(Until {Tabs $o} {param($v) [int]@($v)[0].blocked -ge 1});Start-Sleep 1
   Check 'new navigation after containment reestablishes filtering' (@($t).Count -eq 1 -and [int]$t[0].blocked -ge 1 -and (Hits) -eq $failedHits) "blocked=$($t[0].blocked) hits=$(Hits) failedHits=$failedHits tabs=$(@($t).Count) ids=$(($t|%{$_.id}) -join ',')"
  } else {
   Check "failed response $fault uses a confirmed denial without reaching the origin" ($o.p.MainWindowTitle -like '*Privacy page*' -and [int]$t[0].blocked -ge 1 -and (Hits) -eq $before) "blocked=$($t[0].blocked) hits=$(Hits) title=$($o.p.MainWindowTitle)"
  }
  Stop-Owned $o
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue;Remove-Item $hits -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and a loopback server only (no external traffic). Fixture commands for pause/clear; dialogs driven with BM_CLICK on owned controls. The confirmation questions, the tab menu by real right-click and the Windows passkey settings page are not driven. Password deletion is checked by the engine result only; no credential store is read.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
