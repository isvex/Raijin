[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Cycles=3,[int]$WakeSeconds=120)
# Real PC sleep (S3) and resume with Raijin open (owner-approved run; it sleeps the whole PC). OWNED disposable profile, loopback pages only:
# a text page (active), a looping muted audio page and a plain background tab. Each cycle arms a wake timer (this process's own waitable
# timer, nothing in Windows settings changes), suspends with SetSuspendState, and after resume checks: the sleep really happened; Raijin is
# still running with all its tabs and WebView2 processes (no crash report); it answers commands promptly; the active page loads a new page;
# the background tab still loads when selected; the saved session still lists every tab; and the browser settles back to idle CPU.
# Downloads are not exercised (they would go to the person's Downloads folder).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class SrWin{
 [DllImport("kernel32.dll")]static extern IntPtr CreateWaitableTimer(IntPtr a,bool manual,string name);
 [DllImport("kernel32.dll")]static extern bool SetWaitableTimer(IntPtr h,ref long due,int period,IntPtr f,IntPtr arg,bool resume);
 [DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
 [DllImport("powrprof.dll")]static extern bool SetSuspendState(bool hibernate,bool force,bool wakeupEventsDisabled);
 [DllImport("advapi32.dll")]static extern bool OpenProcessToken(IntPtr p,uint access,out IntPtr t);
 [DllImport("advapi32.dll",CharSet=CharSet.Unicode)]static extern bool LookupPrivilegeValue(string s,string n,out long luid);
 [StructLayout(LayoutKind.Sequential,Pack=4)]struct TP{public int Count;public long Luid;public int Attr;}
 [DllImport("advapi32.dll")]static extern bool AdjustTokenPrivileges(IntPtr t,bool all,ref TP n,int len,IntPtr p,IntPtr r);
 [DllImport("kernel32.dll")]static extern IntPtr GetCurrentProcess();
 // Arms a resume-capable timer, then sleeps the PC; returns when the PC is awake again. The timer handle is closed afterwards.
 public static string SleepFor(int seconds){
  IntPtr tok;if(!OpenProcessToken(GetCurrentProcess(),0x28,out tok))return "no token";
  var tp=new TP{Count=1,Attr=2};if(!LookupPrivilegeValue(null,"SeShutdownPrivilege",out tp.Luid))return "no privilege";
  AdjustTokenPrivileges(tok,false,ref tp,0,IntPtr.Zero,IntPtr.Zero);CloseHandle(tok);
  IntPtr t=CreateWaitableTimer(IntPtr.Zero,true,null);long due=-(long)seconds*10000000L;
  if(!SetWaitableTimer(t,ref due,0,IntPtr.Zero,IntPtr.Zero,true)){CloseHandle(t);return "timer refused "+Marshal.GetLastWin32Error();}
  bool ok=SetSuspendState(false,false,false);int err=Marshal.GetLastWin32Error();CloseHandle(t);return ok?"slept":"suspend refused "+err;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 public static string Title(IntPtr h){var s=new StringBuilder(512);GetWindowText(h,s,512);return s.ToString();}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/sleep-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
# A 2 s 440 Hz tone (16-bit mono WAV) for the muted looping audio tab.
$rate=8000;$n=$rate*2;$ms=New-Object IO.MemoryStream;$bw=New-Object IO.BinaryWriter $ms;$bw.Write([Text.Encoding]::ASCII.GetBytes('RIFF'));$bw.Write([int](36+$n*2));$bw.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$bw.Write([int]16);$bw.Write([int16]1);$bw.Write([int16]1);$bw.Write([int]$rate);$bw.Write([int]($rate*2));$bw.Write([int16]2);$bw.Write([int16]16);$bw.Write([Text.Encoding]::ASCII.GetBytes('data'));$bw.Write([int]($n*2));for($i=0;$i -lt $n;$i++){$bw.Write([int16](3000*[Math]::Sin(2*[Math]::PI*440*$i/$rate)))};$wav=$ms.ToArray()
$serve={param($port,$wav);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1]
 if($path -like '/tone.wav*'){$b=$wav;$type='audio/wav'}else{$type='text/html';$body=if($path -like '/audio*'){"<audio src='/tone.wav' loop autoplay muted></audio>"}else{''};$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>page$path</title><p>page$path</p>$body")}
 $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t,[int]$ms=5000){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt $ms){Start-Sleep -Milliseconds 20};if(Test-Path $f){Remove-Item $f -EA SilentlyContinue;return -1};[int]$w.ElapsedMilliseconds}
function Tabs{[void](Cmd 'state');Start-Sleep -Milliseconds 300;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -like 'tab=*'})}
function Owned{@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"|?{$_.CommandLine -and $_.CommandLine.IndexOf($data,[StringComparison]::OrdinalIgnoreCase) -ge 0})}
function Title{[SrWin]::Title($p.MainWindowHandle)}
function Until([scriptblock]$c,[int]$ms){$w=[Diagnostics.Stopwatch]::StartNew();while($w.ElapsedMilliseconds -lt $ms){if(& $c){return [int]$w.ElapsedMilliseconds};Start-Sleep -Milliseconds 250};-1}
function TreeCpu{$ids=@(Tree $p.Id);$a=($ids|%{Get-Process -Id $_ -EA SilentlyContinue}|%{$_.TotalProcessorTime.TotalMilliseconds}|Measure -Sum).Sum;Start-Sleep 10;$b=(@(Tree $p.Id)|%{Get-Process -Id $_ -EA SilentlyContinue}|%{$_.TotalProcessorTime.TotalMilliseconds}|Measure -Sum).Sum;[math]::Round(($b-$a)/10000/[Environment]::ProcessorCount*100,2)}
$checks=[Collections.Generic.List[object]]::new();$rows=[Collections.Generic.List[object]]::new()
function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
function Save{@{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();cycles=$rows.ToArray();failure=$(if(@($checks|?{!$_.success}).Count){'check failed'}else{$null})}|ConvertTo-Json -Depth 5|Set-Content $Output}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,$wav;Start-Sleep 1
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 [void](Cmd "navigate-active:$base/text");foreach($u in 'audio','background'){Add-Content (Join-Path $data open.txt) "$base/$u"};Start-Sleep 4;[void](Cmd 'select:0');[void](Until {(Title) -like '*page/text*'} 20000);Start-Sleep 12
 $tabs0=@(Tabs).Count;$web0=@(Owned).Count
 Check 'before sleeping: three tabs and the page shown' ($tabs0 -eq 3 -and (Title) -like '*page/text*') "$tabs0 tabs, $web0 WebView2 processes"
 for($k=1;$k -le $Cycles;$k++){
  Write-Host "cycle ${k}: sleeping for about $WakeSeconds s"
  $wall0=[DateTime]::UtcNow;$sw=[Diagnostics.Stopwatch]::StartNew();$res=[SrWin]::SleepFor($WakeSeconds);$asleep=[int]([DateTime]::UtcNow-$wall0).TotalSeconds
  Start-Sleep 10;$p.Refresh();$wer=@(Get-CimInstance Win32_Process -Filter "Name='WerFault.exe'"|?{$_.CommandLine -match "-p $($p.Id)\b"}).Count
  $alive=!$p.HasExited -and $wer -eq 0;$rt=if($alive){Cmd 'state'}else{-1};$tabs=if($alive){@(Tabs).Count}else{0};$web=@(Owned).Count
  $nav=if($alive){[void](Cmd "navigate-active:$base/after-$k");Until {(Title) -like "*page/after-$k*"} 20000}else{-1}
  $bg=if($alive){[void](Cmd 'select:2');Until {(Title) -like '*page/background*'} 20000}else{-1};if($alive){[void](Cmd 'select:0')}
  $sess=[IO.File]::ReadAllText((Join-Path $data 'native-session.v1'));$kept=($sess -like "*$base/audio*") -and ($sess -like "*$base/background*")
  $cpu=if($alive){TreeCpu}else{-1}
  $rows.Add([ordered]@{cycle=$k;suspend=$res;asleepSeconds=$asleep;alive=$alive;errorReports=$wer;stateMs=$rt;tabs=$tabs;webviewProcesses=$web;navigateMs=$nav;backgroundMs=$bg;sessionKept=$kept;idleCpuPercent=$cpu})
  Write-Host ("cycle {0}: {1}, away {2} s, alive {3}, state {4} ms, tabs {5}, WebView2 {6}, new page {7} ms, background tab {8} ms, session kept {9}, idle CPU {10}%" -f $k,$res,$asleep,$alive,$rt,$tabs,$web,$nav,$bg,$kept,$cpu)
  Save
  if(!$alive){break}
 }
 $r=@($rows)
 Check 'the PC really slept every cycle' (@($r|?{$_.suspend -eq 'slept' -and $_.asleepSeconds -ge [Math]::Min(60,$WakeSeconds-20)}).Count -eq $Cycles) (($r|%{"$($_.suspend) $($_.asleepSeconds)s"}) -join '; ')
 Check 'Raijin survives every resume (still running, no crash report)' (@($r|?{$_.alive}).Count -eq $Cycles) (($r|%{"alive=$($_.alive) reports=$($_.errorReports)"}) -join '; ')
 Check 'it answers promptly after resume and keeps all its tabs' (@($r|?{$_.stateMs -ge 0 -and $_.stateMs -le 2000 -and $_.tabs -eq $tabs0}).Count -eq $Cycles) (($r|%{"$($_.stateMs) ms, $($_.tabs) tabs"}) -join '; ')
 Check 'the page area works after resume: a new page loads and the background tab loads when selected' (@($r|?{$_.navigateMs -ge 0 -and $_.backgroundMs -ge 0}).Count -eq $Cycles) (($r|%{"new $($_.navigateMs) ms, background $($_.backgroundMs) ms"}) -join '; ')
 Check 'the saved session still lists every tab' (@($r|?{$_.sessionKept}).Count -eq $Cycles) ''
 Check 'it settles back to idle after resume (under 5% CPU over 10 s)' (@($r|?{$_.idleCpuPercent -ge 0 -and $_.idleCpuPercent -lt 5}).Count -eq $Cycles) (($r|%{"$($_.idleCpuPercent)%"}) -join '; ')
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server};Save}
