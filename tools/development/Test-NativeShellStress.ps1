[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Cycles=8,[int]$Tabs=12)
# Bounded exploratory / long-session pass on an OWNED disposable profile with a loopback-only threaded server (no public site).
# Each cycle: open many tabs without waiting, fire rapid mixed interactions (fast, large, slow-then-cancelled, refused, redirect loop,
# error status, reset, truncated body), select/suspend/pin/zoom/mute at random, close back down; every 3rd cycle restarts the shell
# on the same profile. Asserted: the shell never exits or hangs (every fixture command is taken), the tab count after cleanup is the
# expected one, restart restores the saved session. Recorded: private working set (whole tree), shell handles/threads after each
# cleanup. Growth is judged over the second half of the cycles against the first half, not by one reading.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not('StressServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;
public static class StressServer{
 static TcpListener l; public static int Served; public static int Peak; static int live;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 static void Handle(TcpClient c){int n=Interlocked.Increment(ref live);if(n>Peak)Peak=n;try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h;while((h=r.ReadLine())!=null&&h.Length>0){}
  var p=line.Split(' ')[1];Interlocked.Increment(ref Served);string status="200 OK",extra="";byte[] body;
  if(p.StartsWith("/big")){var sb=new StringBuilder("<title>BIG</title>");for(int i=0;i<40000;i++)sb.Append("<p>row "+i+" lorem ipsum dolor sit amet consectetur</p>");body=Encoding.UTF8.GetBytes(sb.ToString());}
  else if(p.StartsWith("/slow")){Thread.Sleep(8000);body=Encoding.UTF8.GetBytes("<title>SLOW</title>slow");}
  else if(p.StartsWith("/drip")){var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>DRIP</title>");s.Write(hd,0,hd.Length);for(int i=0;i<30;i++){var b=Encoding.ASCII.GetBytes("<p>chunk "+i+"</p>");s.Write(b,0,b.Length);s.Flush();Thread.Sleep(300);}return;}
  else if(p.StartsWith("/loop")){status="302 Found";extra="Location: /loop\r\n";body=new byte[0];}
  else if(p.StartsWith("/redir")){status="302 Found";extra="Location: /p/redirected\r\n";body=new byte[0];}
  else if(p.StartsWith("/err500")){status="500 Internal Server Error";body=Encoding.UTF8.GetBytes("<title>E500</title>boom");}
  else if(p.StartsWith("/reset")){c.Client.LingerState=new LingerOption(true,0);return;}
  else if(p.StartsWith("/half")){var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n<title>HALF</title>");s.Write(hd,0,hd.Length);Thread.Sleep(500);return;}
  else body=Encoding.UTF8.GetBytes("<title>P</title><h1>"+p+"</h1><input value=draft><script>document.title='P'+Math.random()</script>");
  var head=Encoding.ASCII.GetBytes("HTTP/1.1 "+status+"\r\nContent-Type: text/html\r\n"+extra+"Content-Length: "+body.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(head,0,head.Length);if(body.Length>0)s.Write(body,0,body.Length);}}catch{}finally{Interlocked.Decrement(ref live);}}
}
"@}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-stress-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $root data;[void][IO.Directory]::CreateDirectory($data)
$port=[StressServer]::Start();$base="http://127.0.0.1:$port"
$dead=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$dead.Start();$deadPort=$dead.LocalEndpoint.Port;$dead.Stop()
$checks=[Collections.Generic.List[object]]::new();$series=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null;$rng=[Random]::new(20261109)
function Check($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v});if(!$ok){throw "Failed: $n ($v)"}}
function Cmd($text){if($script:p.HasExited){throw "Shell exited (code $($script:p.ExitCode)) before: $text"};Send-NativeCommand $script:p $data $text}
function Tabs{Cmd 'state';Start-Sleep -Milliseconds 400;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab='}).Count}
function Start-Shell{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$h=Wait-Window $script:p 30;if($h -eq [IntPtr]::Zero){throw 'No window'};Start-Sleep 2}
function Sample($label){Start-Sleep -Seconds 4;$script:p.Refresh();$s=Get-TreeStats $script:p.Id;[pscustomobject]@{label=$label;privateMB=$s.privateMB;processes=$s.processes;handles=$script:p.HandleCount;threads=$script:p.Threads.Count;shellWsMB=[math]::Round($script:p.WorkingSet64/1MB,1);tabs=(Tabs);sec=0}}
try{
 Start-Shell;$series.Add((Sample 'start'))
 for($c=1;$c -le $Cycles;$c++){
  $t0=Get-Date
  $urls=@("$base/p/a","$base/big","$base/p/b","$base/redir","$base/err500","$base/slow","$base/drip","http://127.0.0.1:$deadPort/","$base/half","$base/reset","$base/loop","$base/p/c")
  $batch=@();for($i=0;$i -lt $Tabs;$i++){$batch+='new-tab';$batch+="navigate-active:$($urls[$i % $urls.Count])?c=$c&i=$i"};Cmd ($batch -join "`n")
  Start-Sleep -Milliseconds 800
  $n=Tabs;$ops=@()
  for($i=0;$i -lt 40;$i++){$k=$rng.Next($n);switch($rng.Next(8)){0{$ops+="select:$k"}1{$ops+="navigate-active:$($urls[$rng.Next($urls.Count)])?r=$i"}2{$ops+="suspend:$k"}3{$ops+="pin:$k"}4{$ops+="unpin:$k"}5{$ops+="zoom:in"}6{$ops+="mute:$k"}7{$ops+="select:$k";$ops+="navigate-active:$base/p/x$i"}}}
  Cmd ($ops -join "`n");Start-Sleep -Milliseconds 1500
  $mid=Tabs;Check "cycle ${c}: shell alive and responsive after the rapid mixed batch" (!$script:p.HasExited -and $mid -ge 1) "tabs=$mid"
  Cmd "navigate-active:$base/slow?z=$c";Cmd "navigate-active:$base/p/after$c";Cmd "navigate-active:$base/drip?z=$c";Cmd 'zoom:reset'
  $n=Tabs;$closes=@();for($i=$n-1;$i -ge 1;$i--){$closes+="close:$i"};Cmd ($closes -join "`n");Start-Sleep -Milliseconds 1200
  $left=Tabs;Check "cycle ${c}: cleanup leaves the shell responsive with at least one tab" ($left -ge 1) "tabs=$left (pinned tabs may remain)"
  for($i=$left-1;$i -ge 0;$i--){Cmd "unpin:$i"};$more=Tabs
  if($more -gt 1){$cl=@();for($i=$more-1;$i -ge 1;$i--){$cl+="close:$i"};Cmd ($cl -join "`n");Start-Sleep 1}
  Cmd "navigate-active:$base/p/home$c";Start-Sleep -Milliseconds 800
  $o=Sample "cycle$c-clean";$o.sec=[math]::Round(((Get-Date)-$t0).TotalSeconds,1);$series.Add($o)
  Check "cycle ${c}: back to one tab after cleanup" ($o.tabs -eq 1) "tabs=$($o.tabs) privateMB=$($o.privateMB) handles=$($o.handles) threads=$($o.threads)"
  if($c % 3 -eq 0){
   Cmd 'new-tab';Cmd "navigate-active:$base/p/r1";Cmd 'new-tab';Cmd "navigate-active:$base/big?r";Start-Sleep 2
   Stop-NativeFixture $script:p $data;Check "cycle ${c}: restart exits cleanly" $script:p.HasExited "exit=$($script:p.ExitCode)"
   Start-Shell;$rt=Tabs;Check "cycle ${c}: restart restores the saved session (3 tabs)" ($rt -eq 3) "tabs=$rt"
   Cmd 'close:2';Cmd 'close:1';Start-Sleep 1
  }
 }
 $clean=@($series|Where-Object{$_.label -like 'cycle*-clean'})
 $half=[math]::Floor($clean.Count/2);$first=@($clean|Select-Object -First $half);$last=@($clean|Select-Object -Last $half)
 function Avg($a,$f){($a|ForEach-Object{$_.$f}|Measure-Object -Average).Average}
 foreach($f in 'privateMB','handles','threads','processes'){$a=Avg $first $f;$b=Avg $last $f;$g=if($a){[math]::Round(($b-$a)/$a*100,1)}else{0};$checks.Add(@{name="growth $f (second-half mean vs first-half mean, recorded)";success=$true;value="first=$([math]::Round($a,1)) last=$([math]::Round($b,1)) change=$g%"})}
 $hg=(Avg $last 'handles')-(Avg $first 'handles');Check 'handles do not grow without bound (second-half mean within +150 of first-half)' ($hg -le 150) "delta=$([math]::Round($hg,1))"
 $mg=(Avg $last 'privateMB')/[math]::Max(1,(Avg $first 'privateMB'));Check 'private memory after cleanup within 1.5x between halves (means, not one reading)' ($mg -le 1.5) "ratio=$([math]::Round($mg,2))"
 Check 'server saw the load' ([StressServer]::Served -gt 50) "served=$([StressServer]::Served) peakConcurrent=$([StressServer]::Peak)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($script:p -and -not $script:p.HasExited){Stop-NativeFixture $script:p $data};[StressServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;cycles=$Cycles;tabsPerCycle=$Tabs;checks=$checks.ToArray();series=$series.ToArray();scope='Owned disposable profile, loopback server only, seeded random interaction (seed 20261109). Not covered: real sites, media decode, uploads, multi-hour soak, GPU/driver faults.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$series|Format-Table label,privateMB,processes,handles,threads,shellWsMB,tabs,sec
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -Wrap
