[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# "Restart to update" in one window while another Raijin window (its own process) has a running download (0.10.128 close warning).
# The restarting window closes without asking; the other window asks "Downloads in progress". Keep downloading: the download
# continues, the updater gives up for now ("still open in another window", update stays ready) and reopens Raijin unchanged.
# Restart again, Close anyway: the update installs and Raijin reopens updated. Same owned setup as Test-NativeShellAppUpdate.ps1:
# owned copy of the fault-injection package folder, loopback GitHub stand-in, disposable P-256 key trusted only via the test
# override, throttled loopback download server. Owned windows/data only; WM_COMMAND/BM_CLICK go to owned windows only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
. (Join-Path $PSScriptRoot NativeTestCrypto.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class UpdDlWin {
 public delegate bool EnumProc(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 static string Cls(IntPtr h){var s=new StringBuilder(256);GetClassNameW(h,s,256);return s.ToString();}
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowTextW(h,s,512);return s.ToString();}
 public static List<IntPtr> Top(uint pid, string cls){var r=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)&&Cls(h)==cls)r.Add(h);return true;},IntPtr.Zero);return r;}
 public static IntPtr Control(IntPtr root, int id){IntPtr f=IntPtr.Zero;EnumChildWindows(root,(h,l)=>{if(GetDlgCtrlID(h)==id){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
'@
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-update-restart-dl-'+[guid]::NewGuid().ToString('N').Substring(0,10));[void][IO.Directory]::CreateDirectory($work)
# The program copy lives outside %LOCALAPPDATA%: packaged tool shells virtualize that folder for child processes, which hides the
# real image path from Raijin's same-folder process check (see the note in Test-NativeShellAppUpdate.ps1).
$progRoot=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot ('../../.artifacts/update-restart-dl/'+(Split-Path $work -Leaf))));[void][IO.Directory]::CreateDirectory($progRoot)
$srv=Join-Path $work srv;$appDir=Join-Path $progRoot app;$data=Join-Path $work data;foreach($d in $srv,$data){[void][IO.Directory]::CreateDirectory($d)}
$source=Split-Path ([IO.Path]::GetFullPath($NativeExe));robocopy $source $appDir /E /XD verification verification-regressions verification-targeted verification-close-warning /NFL /NDL /NJH /NJS /NP | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/THIRD-PARTY-NOTICES.md') -Destination (Join-Path $appDir THIRD-PARTY-NOTICES.md)
$exe=Join-Path $appDir RaijinNative.exe
$key=[RaijinTestCrypto]::NewKey('p256');$spki=[Convert]::ToBase64String([RaijinTestCrypto]::Spki($key))
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$dlPort=Free-Port;$base="http://127.0.0.1:$port"
$good=Join-Path $work pkg-good;robocopy $appDir $good /E /NFL /NDL /NJH /NJS /NP | Out-Null;[IO.File]::WriteAllText((Join-Path $good Assets/update-marker.txt),'0.11.1.0')
$built=& (Join-Path $PSScriptRoot New-NativeUpdatePackage.ps1) -SourceDirectory $good -Version '0.11.1.0' -Sequence 11 -OutputDirectory (Join-Path $work out)
$bytes=[Text.Encoding]::UTF8.GetBytes([IO.File]::ReadAllText($built.payload));$sig=([Security.Cryptography.ECDsa]$key).SignData($bytes,[Security.Cryptography.HashAlgorithmName]::SHA256)
(@{payload=[Convert]::ToBase64String($bytes);signature=[Convert]::ToBase64String($sig)}|ConvertTo-Json -Compress)|Set-Content (Join-Path $srv raijin-update.json) -NoNewline
$pkgName=Split-Path $built.package -Leaf;Copy-Item $built.package (Join-Path $srv $pkgName)
$list=@(@{tag_name=$built.tag;name='Raijin 0.11.1';draft=$false;prerelease=$false;published_at='2026-11-02T00:00:00Z';assets=@(@{name='raijin-update.json';browser_download_url="$base/isvex/Raijin/releases/download/$($built.tag)/raijin-update.json"},@{name=$pkgName;browser_download_url="$base/isvex/Raijin/releases/download/$($built.tag)/$pkgName"})})
(ConvertTo-Json @($list) -Depth 5 -Compress)|Set-Content (Join-Path $srv releases.json) -NoNewline
$jobs=@(Start-Job -ArgumentList $port,$srv -ScriptBlock{param($port,$srv)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$s.ReadTimeout=2000;$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};while($h=$r.ReadLine()){}
  $target=($request -split ' ')[1];$status='200 OK';$extra='';$file=$null
  if($target -eq '/api/repos/isvex/Raijin/releases?per_page=30'){$file=Join-Path $srv releases.json}
  elseif($target -match '^/isvex/Raijin/releases/download/[A-Za-z0-9.-]+/([A-Za-z0-9.-]+)$'){$status='302 Found';$extra="Location: http://127.0.0.1:$port/objects/$($Matches[1])?token=x`r`n"}
  elseif($target -match '^/objects/([A-Za-z0-9.-]+)\?token=x$' -and (Test-Path (Join-Path $srv $Matches[1]))){$file=Join-Path $srv $Matches[1]}
  elseif($target -eq '/page'){}else{$status='404 Not Found'}
  $body=if($file){[IO.File]::ReadAllBytes($file)}elseif($target -eq '/page'){[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>page</title><h1>page</h1>')}else{,[byte[]]@()}
  $ct=if($target -eq '/page'){'text/html'}else{'application/octet-stream'}
  $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Length: $($body.Length)`r`nContent-Type: $ct`r`n${extra}Connection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}})
$jobs+=Start-Job -ArgumentList $dlPort -ScriptBlock{param($port)
 $b=New-Object byte[] 65536;for($j=0;$j -lt 65536;$j++){$b[$j]=[byte]($j -band 255)}
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $name=(($line -split ' ')[1] -split '[/?]')[2];$size=400MB
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=`"$name`"`r`nContent-Length: $size`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length)
   $sent=0;while($sent -lt $size){$s.Write($b,0,65536);$sent+=65536;Start-Sleep -Milliseconds 40}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
foreach($w in $port,$dlPort){$ok=$false;for($i=0;$i -lt 100 -and !$ok;$i++){try{$t=[Net.Sockets.TcpClient]::new('127.0.0.1',$w);$t.Dispose();$ok=$true}catch{Start-Sleep -Milliseconds 100}};if(!$ok){throw 'Fixture server did not start.'}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$timeline=[Collections.Generic.List[string]]::new();$old=@($env:RAIJIN_TEST_GITHUB_BASE,$env:RAIJIN_TEST_UPDATE_KEY);$t0=Get-Date
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Note($m){$timeline.Add(('{0,6:N1}s {1}' -f ((Get-Date)-$t0).TotalSeconds,$m))}
function Cmd($proc,$v){$f=Join-Path $data "native-commands-$($proc.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Kumo-Restored($proc){
 Cmd $proc 'state'
 $lines=Get-Content (Join-Path $data native-state.txt)
 @($lines|Where-Object {$_ -match '^space=0;.*;tabs=2;head=[^;]+;name=Updater Kumo$'}).Count -eq 1 -and
  @($lines|Where-Object {$_ -match '^tab=.*;space=0;'}).Count -eq 2
}
function UpdState($proc){Cmd $proc 'state';$t=Get-Content (Join-Path $data native-update-state.txt) -Raw;$m=@{};foreach($pair in ($t -split "`n")[0].Trim() -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};$m.text=(($t -split "`n")[1] -replace '^text=','').Trim();[pscustomobject]$m}
function Running($proc){Cmd $proc 'state';Start-Sleep -Milliseconds 150;@([IO.File]::ReadAllLines((Join-Path $data native-downloads-state.txt))|Where-Object{$_ -match '^d=\d+;.*running=true;'})}
function Received($proc){$r=@(Running $proc);if($r.Count){[long](($r[0] -split 'received=')[1] -split ';')[0]}else{-1}}
function Ours{@(Get-Process RaijinNative -ErrorAction Ignore|?{$_.Path -and $_.Path.StartsWith($appDir+'\',[StringComparison]::OrdinalIgnoreCase)})}
function Updaters{@(Get-Process raijin-updater -ErrorAction Ignore|?{$_.Path -and $_.Path.StartsWith($data+'\',[StringComparison]::OrdinalIgnoreCase)})}
function Launch{$env:RAIJIN_TEST_GITHUB_BASE=$base;$env:RAIJIN_TEST_UPDATE_KEY=$spki;try{$q=Start-Process $exe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru}finally{$env:RAIJIN_TEST_GITHUB_BASE=$old[0];$env:RAIJIN_TEST_UPDATE_KEY=$old[1]};for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $q 'state';return $q}catch{}};throw 'The owned window did not start.'}
# The updater runs the new program once with --update-self-check, from the same folder: a process that has ended is not the reopened window.
function Adopt($skip,[int]$sec=120){$deadline=(Get-Date).AddSeconds($sec);do{$n=Ours|?{$_.Id -notin $skip}|Select-Object -First 1;if($n){for($j=0;$j -lt 80 -and !$n.HasExited;$j++){Start-Sleep -Milliseconds 250;try{Cmd $n 'state';return $n}catch{}}};Start-Sleep -Milliseconds 250}while((Get-Date) -lt $deadline);$null}
function Question($proc,[int]$sec=10){$deadline=(Get-Date).AddSeconds($sec);do{$q=@([UpdDlWin]::Top([uint32]$proc.Id,'#32770'));if($q.Count){return $q[0]};Start-Sleep -Milliseconds 150}while((Get-Date) -lt $deadline);[IntPtr]::Zero}
function Restart-From($proc){Cmd $proc 'settings';Start-Sleep 1;$proc.Refresh();$btn=[UpdDlWin]::Control($proc.MainWindowHandle,215);Check "window $($proc.Id) offers Restart to update" ($btn -ne [IntPtr]::Zero) "button=$btn";[void][UpdDlWin]::SendMessageW($btn,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero)}
$a=$null;$b=$null
try{
 [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`n")
 $a=Launch;Note "window A $($a.Id)"
 Cmd $a "navigate-active:$base/page"
 Cmd $a 'space-new:0:1:Updater Kumo'
 Cmd $a 'space-tab:0'
 Cmd $a "navigate-active:$base/page?second"
 Cmd $a 'select:0'
 Check 'the initiating window has two tabs in one Kumo before the update' (Kumo-Restored $a) 'the starting window owns both tabs'
 Cmd $a 'update-check';for($i=0;$i -lt 240;$i++){$s=UpdState $a;if($s.state -notin 'checking','downloading'){break};Start-Sleep -Milliseconds 250}
 Check 'update 0.11.1 is downloaded and ready' ($s.state -eq 'ready' -and $s.latest -eq '0.11.1.0') "$($s.state) $($s.text)"
 $b=Launch;Note "window B $($b.Id)";Cmd $b "navigate-active:$base/page";Start-Sleep 1
 Cmd $b "navigate-active:http://127.0.0.1:$dlPort/f/big.bin";for($i=0;$i -lt 60 -and (Received $b) -le 0;$i++){Start-Sleep -Milliseconds 300}
 Check 'window B has a running download' ((Received $b) -gt 0) "received=$(Received $b)"
 # 1. Restart from A, keep downloading in B.
 Restart-From $a;Note 'A: Restart to update';[void]$a.WaitForExit(30000);Note "A exited=$($a.HasExited)"
 Check 'the restarting window closes without asking' ($a.HasExited) "exited=$($a.HasExited)"
 $q=Question $b 15;Note "B question=$q exited=$($b.HasExited) mainVisible=$([UpdDlWin]::Top([uint32]$b.Id,'RaijinNativeShell').Count) result=$(Get-Content (Join-Path $data Updates\last-result.txt) -Raw -ErrorAction SilentlyContinue) updaters=$((Updaters).Count) ours=$((Ours|% Id) -join ',') cmd=$((Get-CimInstance Win32_Process -Filter "Name='RaijinNative.exe' OR Name='raijin-updater.exe'"|?{$_.CommandLine -and ($_.CommandLine.Contains($work) -or $_.CommandLine.Contains($progRoot))}|%{"[$($_.ProcessId) $($_.CommandLine)]"}) -join ' ')"
 Check 'the other window asks before canceling its download' ($q -ne [IntPtr]::Zero -and [UpdDlWin]::Title($q) -eq 'Downloads in progress') "question=$q"
 [void][UpdDlWin]::PostMessageW($q,0x0111,[IntPtr]2,[IntPtr]::Zero);Note 'B: Keep downloading';$r0=Received $b
 $ready=Join-Path $data Updates\ready.json;$result=Join-Path $data Updates\last-result.txt
 $deadline=(Get-Date).AddSeconds(150);do{Start-Sleep 5;$n=@(Ours|?{$_.Id -notin @($a.Id,$b.Id)});Note "watch: ours=$((Ours|% Id) -join ',') updaters=$((Updaters|% Id) -join ',') result=$(Test-Path (Join-Path $data Updates\last-result.txt)) bRecv=$(Received $b)"}while(!$n.Count -and (Get-Date) -lt $deadline)
 $c=Adopt @($a.Id,$b.Id) 30;Note "reopened C $(if($c){$c.Id})";$r=if($c){(UpdState $c).last}else{''};Note "updater result: $r" # The reopened window takes the one-time result
 Check 'Keep downloading: the update waits and reports the open window' ($r -eq 'failed=Raijin was still open in another window.' -and (Test-Path $ready)) "result=$r ready=$(Test-Path $ready)"
 Check 'Raijin reopens unchanged and the update stays ready' ($c -and !(Test-Path (Join-Path $appDir Assets/update-marker.txt))) "reopened=$($c -ne $null) marker=$(Test-Path (Join-Path $appDir Assets/update-marker.txt))"
 Check 'the deferred update reopens the initiating window with its Kumo' ($c -and (Kumo-Restored $c)) 'both original Kumo tabs'
 $r1=Received $b
 Check 'Keep downloading: the download in B kept running through the restart' (!$b.HasExited -and $r1 -gt $r0) "received $r0 -> $r1"
 for($i=0;$i -lt 40 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 $s=UpdState $c;Note "C update state=$($s.state) text=$($s.text)"
 Check 'the reopened window offers the update again' ($s.state -eq 'ready') "$($s.state) $($s.text)"
 # 2. Restart again from C, Close anyway in B.
 Restart-From $c;Note 'C: Restart to update';[void]$c.WaitForExit(30000)
 $q=Question $b;Check 'asked again on the second restart' ($q -ne [IntPtr]::Zero) "question=$q"
 [void][UpdDlWin]::PostMessageW($q,0x0111,[IntPtr]6,[IntPtr]::Zero);Note 'B: Close anyway';[void]$b.WaitForExit(30000);Note "B exited=$($b.HasExited)"
 Check 'Close anyway closes the other window' ($b.HasExited) "exited=$($b.HasExited)"
 $d=Adopt @($a.Id,$b.Id,$c.Id) 150;Note "reopened D $(if($d){$d.Id})";$r=if($d){(UpdState $d).last}else{''};Note "updater result: $r"
 Check 'Close anyway: the update installs and Raijin reopens updated' ($r -eq 'installed=0.11.1.0' -and $d -and (Get-Content (Join-Path $appDir Assets/update-marker.txt) -Raw -ErrorAction SilentlyContinue) -eq '0.11.1.0') "result=$r reopened=$($d -ne $null)"
 Check 'the completed update returns to one initiating window and its Kumo' ($d -and (Kumo-Restored $d) -and @(Ours).Count -eq 1) 'no duplicate window or Kumo after retry'
 $left=@(Get-ChildItem (Join-Path $data downloads) -File -ErrorAction SilentlyContinue|?{$_.Name -like 'big.bin*' -and $_.Length -ge 400MB})
 Check 'Close anyway: the download did not complete' ($left.Count -eq 0) (($left|% Name) -join ',')
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 foreach($x in Ours){foreach($q in [UpdDlWin]::Top([uint32]$x.Id,'#32770')){[void][UpdDlWin]::PostMessageW($q,0x0111,[IntPtr]2,[IntPtr]::Zero)};Start-Sleep 1;Stop-NativeFixture $x $data;[void]$x.WaitForExit(15000);if(!$x.HasExited){Stop-Process -Id $x.Id -Force -ErrorAction SilentlyContinue}}
 for($i=0;$i -lt 120 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 $env:RAIJIN_TEST_GITHUB_BASE=$old[0];$env:RAIJIN_TEST_UPDATE_KEY=$old[1];foreach($j in $jobs){Stop-Job $j;Remove-Job $j};([IDisposable]$key).Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();timeline=$timeline.ToArray();scope='Owned copy of the fault-injection package folder and owned data; loopback GitHub stand-in; disposable P-256 test key trusted only via the test override; throttled loopback download; owned windows only.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize|Out-String -Width 220
$timeline
