[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate,[string]$SecondExe)
# -SecondExe (the fault-injection build; the normal build refuses a second owned-profile launch) adds the two-window check.
# Close warning with running or paused downloads (main.rs downloads_allow_close), matching Chrome/Edge: closing the window asks first,
# "Keep downloading" (and closing the question) keeps the window and the transfer, "Close anyway" closes and cancels it. Closing the last
# tab asks too; with no running download a close does not ask. Throttled loopback server, owned disposable profile, fixture command channel;
# the window close is a posted WM_CLOSE (what the title-bar button and Alt+F4 send) and answers are WM_COMMAND to the owned question box.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class DlCloseWin {
 public delegate bool EnumProc(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 static string Text(IntPtr h){var s=new StringBuilder(1024);GetWindowTextW(h,s,1024);return s.ToString();}
 static string Cls(IntPtr h){var s=new StringBuilder(256);GetClassNameW(h,s,256);return s.ToString();}
 public static List<IntPtr> Top(uint pid, string cls){var r=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)&&(cls==null||Cls(h)==cls))r.Add(h);return true;},IntPtr.Zero);return r;}
 public static string Title(IntPtr h){return Text(h);}
 public static List<string> Children(IntPtr d){var r=new List<string>();EnumChildWindows(d,(h,l)=>{r.Add(GetDlgCtrlID(h)+"|"+Cls(h)+"|"+Text(h));return true;},IntPtr.Zero);return r;}
}
'@
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$b=$null;$main=[IntPtr]::Zero
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$port=Free-Port;$pagePort=Free-Port
$jobs=@(Start-Job -ArgumentList $port -ScriptBlock{param($port)
 $b=New-Object byte[] 65536;for($j=0;$j -lt 65536;$j++){$b[$j]=[byte]($j -band 255)}
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $name=(($line -split ' ')[1] -split '[/?]')[2];$size=200MB
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=`"$name`"`r`nContent-Length: $size`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length)
   $sent=0;while($sent -lt $size){$s.Write($b,0,65536);$sent+=65536;Start-Sleep -Milliseconds 40}
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}})
$jobs+=Start-Job -ArgumentList $pagePort -ScriptBlock{param($port)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=1500;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if([string]::IsNullOrEmpty($line)){continue};while($x=$r.ReadLine()){}
   $b=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>page</title><h1>page</h1>')
   $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)
  }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
foreach($wait in $port,$pagePort){$ok=$false;for($i=0;$i -lt 100 -and !$ok;$i++){try{$t=[Net.Sockets.TcpClient]::new('127.0.0.1',$wait);$t.Dispose();$ok=$true}catch{Start-Sleep -Milliseconds 100}};if(!$ok){throw 'Fixture server did not start.'}}
$data=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA ('RaijinDevTests\native-download-close-'+[guid]::NewGuid().ToString('N').Substring(0,10))));[void][IO.Directory]::CreateDirectory($data)
$downloadsDir=Join-Path $data downloads
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*20 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50}}
function Downloads{Cmd 'state';Start-Sleep -Milliseconds 150;@([IO.File]::ReadAllLines((Join-Path $data native-downloads-state.txt))|Where-Object{$_ -match '^d=\d+;'}|ForEach-Object{$o=@{};foreach($kv in (($_ -split ';status=',2)[0] -split ';')){$k,$v=$kv -split '=',2;$o[$k]=$v};[pscustomobject]$o})}
function Tabs{Cmd 'state';Start-Sleep -Milliseconds 150;@([IO.File]::ReadAllLines((Join-Path $data native-state.txt))|Where-Object{$_ -like 'tab=*'}).Count}
function Launch{
 $a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($InPrivate){$a+='--inprivate'}
 $script:p=Start-Process $NativeExe -ArgumentList $a -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 for($i=0;$i -lt 40;$i++){$script:p.Refresh();if($script:p.MainWindowHandle -ne [IntPtr]::Zero){break};Start-Sleep -Milliseconds 250};$script:main=$script:p.MainWindowHandle
 if($script:main -eq [IntPtr]::Zero){throw 'main window not found'}
 Cmd "navigate-active:http://127.0.0.1:$pagePort/ordinary";Start-Sleep 2
}
function Question([int]$sec=5){$deadline=(Get-Date).AddSeconds($sec);do{$q=@([DlCloseWin]::Top([uint32]$p.Id,'#32770'));if($q.Count){return $q[0]};Start-Sleep -Milliseconds 150}while((Get-Date) -lt $deadline);[IntPtr]::Zero}
function Answer($q,[int]$id){[void][DlCloseWin]::PostMessageW($q,0x0111,[IntPtr]$id,[IntPtr]::Zero);$deadline=(Get-Date).AddSeconds(5);while([DlCloseWin]::Top([uint32]$p.Id,'#32770').Count -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 100}}
function Close-Window{[void][DlCloseWin]::PostMessageW($main,0x0010,[IntPtr]::Zero,[IntPtr]::Zero)}
function Running{@(Downloads|Where-Object{$_.running -eq 'true'})}
function Start-Download($name){Cmd "navigate-active:http://127.0.0.1:$port/f/$name";$deadline=(Get-Date).AddSeconds(20);do{$r=@(Running|Where-Object{$_.uri -like "*/$name" -and [long]$_.received -gt 0});if($r.Count){return};Start-Sleep -Milliseconds 300}while((Get-Date) -lt $deadline);throw "download did not start: $name"}
try{
 Launch
 Close-Window;$q=Question 3;Check 'no running download: close does not ask' ($q -eq [IntPtr]::Zero) "question=$q"
 $deadline=(Get-Date).AddSeconds(20);while(!$p.HasExited -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 200};Check 'no running download: window closes' $p.HasExited "exited=$($p.HasExited)"
 Launch
 Start-Download 'first.bin'
 Close-Window;$q=Question
 Check 'running download: closing the window asks' ($q -ne [IntPtr]::Zero) "question=$q"
 $title=[DlCloseWin]::Title($q);$kids=[DlCloseWin]::Children($q)-join ' ; '
 Check 'question names the downloads and both answers' ($title -eq 'Downloads in progress' -and $kids -match 'If you close Raijin now, it will be canceled' -and $kids -match '2\|Button\|Keep downloading' -and $kids -match '6\|Button\|Close anyway') "$title :: $kids"
 Answer $q 2;Start-Sleep 1
 Check 'Keep downloading: window and transfer stay' (!$p.HasExited -and @(Running).Count -eq 1) "exited=$($p.HasExited) running=$(@(Running).Count)"
 Close-Window;$q=Question;Check 'asks again on the next close' ($q -ne [IntPtr]::Zero) "question=$q"
 [void][DlCloseWin]::PostMessageW($q,0x0010,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep 1 # Closing the question keeps downloading
 Check 'closing the question keeps window and transfer' (!$p.HasExited -and @(Running).Count -eq 1 -and [DlCloseWin]::Top([uint32]$p.Id,'#32770').Count -eq 0) "exited=$($p.HasExited) running=$(@(Running).Count)"
 if($SecondExe){ # Every window is its own process with its own downloads: closing a window without downloads does not ask and leaves the other's transfer running.
  $ba=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($InPrivate){$ba+='--inprivate'};$script:b=Start-Process $SecondExe -ArgumentList $ba -PassThru;$b=$script:b;$bm=[IntPtr]::Zero
  for($i=0;$i -lt 80 -and $bm -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 250;$b.Refresh();$bm=$b.MainWindowHandle};Start-Sleep 2
  Check 'second window opened' ($bm -ne [IntPtr]::Zero -and !$b.HasExited) "window=$bm"
  [void][DlCloseWin]::PostMessageW($bm,0x0010,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep 3;$bq=@([DlCloseWin]::Top([uint32]$b.Id,'#32770')).Count
  [void]$b.WaitForExit(20000)
  Check 'second window without downloads: closes without asking' ($bq -eq 0 -and $b.HasExited) "questions=$bq exited=$($b.HasExited)"
  Check 'first window keeps its transfer' (!$p.HasExited -and @(Running).Count -eq 1 -and [DlCloseWin]::Top([uint32]$p.Id,'#32770').Count -eq 0) "running=$(@(Running).Count)"
 }
 Cmd 'download-pause:0';Start-Sleep 1;$d=@(Downloads)[0]
 Check 'download paused' ($d.paused -eq 'true') "paused=$($d.paused)"
 $tabs=Tabs;Cmd "close:0";$q=Question
 Check 'paused download: closing the last tab asks' ($tabs -eq 1 -and $q -ne [IntPtr]::Zero) "tabs=$tabs question=$q"
 Answer $q 2;Start-Sleep 1
 Check 'Keep downloading: last tab and paused transfer stay' (!$p.HasExited -and (Tabs) -eq 1 -and @(Downloads|Where-Object{$_.paused -eq 'true'}).Count -eq 1) "exited=$($p.HasExited) tabs=$(Tabs)"
 Cmd 'download-resume:0';Start-Sleep 1
 Check 'resumed after keeping' (@(Running).Count -eq 1 -and @(Downloads)[0].paused -eq 'false') "running=$(@(Running).Count)"
 Close-Window;$q=Question;Check 'asks before Close anyway' ($q -ne [IntPtr]::Zero) "question=$q"
 Answer $q 6
 $deadline=(Get-Date).AddSeconds(30);while(!$p.HasExited -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 200}
 Check 'Close anyway: window closes' $p.HasExited "exited=$($p.HasExited)"
 $left=@(Get-ChildItem $downloadsDir -File -ErrorAction SilentlyContinue|Where-Object{$_.Name -like 'first.bin*' -and $_.Length -ge 200MB})
 Check 'Close anyway: the transfer did not complete' ($left.Count -eq 0) (($left|ForEach-Object Name) -join ',')
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 if($p -and !$p.HasExited){foreach($q in [DlCloseWin]::Top([uint32]$p.Id,'#32770')){[void][DlCloseWin]::PostMessageW($q,0x0111,[IntPtr]2,[IntPtr]::Zero)};Start-Sleep 1;Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 if($b -and !$b.HasExited){Stop-NativeFixture $b $data;[void]$b.WaitForExit(15000);if(!$b.HasExited){Stop-Process -Id $b.Id -Force -ErrorAction SilentlyContinue}}
 foreach($j in $jobs){Stop-Job $j;Remove-Job $j}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();
   scope='Owned disposable profile, files under <data>\downloads, throttled loopback server, posted WM_CLOSE and WM_COMMAND to owned windows only.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize|Out-String -Width 220
