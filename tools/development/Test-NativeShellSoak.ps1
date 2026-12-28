[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$DurationMinutes=150,[switch]$NoPublic,[int]$RestartEvery=4)
# Long browsing session on an OWNED disposable profile (normal build). Mixes a repeatable loopback workload (fast/large/slow/drip/redirect/
# error/reset/refused pages, a looping audio tab that is muted so it stays inaudible, downloads including a cancelled one, rapid random tab
# operations, suspend, pin, zoom, mute) with a few representative public pages (read-only, no accounts, no personal data; skip with -NoPublic).
# Every cycle ends at the SAME equivalent point (one tab, downloads cleared, 40 s settle) where the whole owned process tree is measured:
# private working set, process count, shell handles/threads, tree CPU seconds, and the round-trip latency of a fixture command (responsiveness).
# Growth is judged on those equivalent points (first third vs last third of cycles), not on any single reading. A restart of the same profile
# every N cycles checks session restore. Results are written after every sample so an interrupted run keeps its data.
# Not done here: PC suspend/resume (would sleep the whole machine and the owner's apps).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not('SoakServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;
public static class SoakServer{
 static TcpListener l; public static int Served;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 static byte[] wav;static byte[] Wav(){if(wav!=null)return wav;int sr=8000,n=sr*20;var m=new MemoryStream();var w=new BinaryWriter(m);w.Write(Encoding.ASCII.GetBytes("RIFF"));w.Write(36+n);w.Write(Encoding.ASCII.GetBytes("WAVEfmt "));w.Write(16);w.Write((short)1);w.Write((short)1);w.Write(sr);w.Write(sr);w.Write((short)1);w.Write((short)8);w.Write(Encoding.ASCII.GetBytes("data"));w.Write(n);for(int i=0;i<n;i++)w.Write((byte)(128+(int)(30*Math.Sin(i*2*Math.PI*330/sr))));wav=m.ToArray();return wav;}
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h;while((h=r.ReadLine())!=null&&h.Length>0){}
  var p=line.Split(' ')[1];Interlocked.Increment(ref Served);string status="200 OK",extra="",type="text/html";byte[] body;
  if(p.StartsWith("/big")){var sb=new StringBuilder("<title>BIG</title>");for(int i=0;i<30000;i++)sb.Append("<p>row "+i+" lorem ipsum dolor sit amet consectetur</p>");body=Encoding.UTF8.GetBytes(sb.ToString());}
  else if(p.StartsWith("/slow")){Thread.Sleep(8000);body=Encoding.UTF8.GetBytes("<title>SLOW</title>slow");}
  else if(p.StartsWith("/drip")){var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>DRIP</title>");s.Write(hd,0,hd.Length);for(int i=0;i<20;i++){var b=Encoding.ASCII.GetBytes("<p>chunk "+i+"</p>");s.Write(b,0,b.Length);s.Flush();Thread.Sleep(400);}return;}
  else if(p.StartsWith("/loop")){status="302 Found";extra="Location: /loop\r\n";body=new byte[0];}
  else if(p.StartsWith("/redir")){status="302 Found";extra="Location: /p/redirected\r\n";body=new byte[0];}
  else if(p.StartsWith("/err500")){status="500 Internal Server Error";body=Encoding.UTF8.GetBytes("<title>E500</title>boom");}
  else if(p.StartsWith("/reset")){c.Client.LingerState=new LingerOption(true,0);return;}
  else if(p.StartsWith("/half")){var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n<title>HALF</title>");s.Write(hd,0,hd.Length);Thread.Sleep(400);return;}
  else if(p.StartsWith("/tone.wav")){body=Wav();type="audio/wav";}
  else if(p.StartsWith("/media"))body=Encoding.UTF8.GetBytes("<title>media</title><audio src='/tone.wav' loop></audio>");
  else if(p.StartsWith("/download")){int mb=15;var q=p.IndexOf("mb=");if(q>0)int.TryParse(p.Substring(q+3).Split('&')[0],out mb);long size=(long)mb*1024*1024;var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"soak.bin\"\r\nContent-Length: "+size+"\r\nConnection: close\r\n\r\n");s.Write(hd,0,hd.Length);var buf=new byte[65536];long sent=0;while(sent<size){int n=(int)Math.Min(buf.Length,size-sent);s.Write(buf,0,n);sent+=n;Thread.Sleep(15);}return;}
  else body=Encoding.UTF8.GetBytes("<title>P</title><h1>"+p+"</h1><input value=draft><script>document.title='P'+Math.random()</script>");
  var head=Encoding.ASCII.GetBytes("HTTP/1.1 "+status+"\r\nContent-Type: "+type+"\r\n"+extra+"Content-Length: "+body.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(head,0,head.Length);if(body.Length>0)s.Write(body,0,body.Length);}}catch{}}
}
"@}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-soak-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $root data;[void][IO.Directory]::CreateDirectory($data)
$port=[SoakServer]::Start();$base="http://127.0.0.1:$port"
$dl=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$dl.Start();$deadPort=$dl.LocalEndpoint.Port;$dl.Stop()
$public=@('https://en.wikipedia.org/wiki/Main_Page','https://example.com/','https://www.mozilla.org/en-US/','https://github.com/','https://www.bbc.com/news','https://www.nasa.gov/','https://www.python.org/','https://www.rust-lang.org/')
$rng=[Random]::new(20261110);$series=[Collections.Generic.List[object]]::new();$events=[Collections.Generic.List[string]]::new();$failure=$null;$script:p=$null;$started=Get-Date
function Ev($m){$events.Add("$([math]::Round(((Get-Date)-$started).TotalMinutes,1)) min: $m")}
function Save($final){@{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;started=$started.ToString('s');minutes=[math]::Round(((Get-Date)-$started).TotalMinutes,1);requestedMinutes=$DurationMinutes;failure=$failure;final=[bool]$final;events=$events.ToArray();series=$series.ToArray();served=[SoakServer]::Served;public=(-not $NoPublic);scope='Owned disposable profile; normal build; loopback workload plus a few public pages; no accounts. PC suspend/resume not performed.'}|ConvertTo-Json -Depth 5|Set-Content $Output}
function Cmd($t){if($script:p.HasExited){throw "Shell exited (code $($script:p.ExitCode)) before: $t"};Send-NativeCommand $script:p $data $t}
function Latency{$sw=[Diagnostics.Stopwatch]::StartNew();Cmd 'state';$sw.ElapsedMilliseconds}
function TabCount{Cmd 'state';Start-Sleep -Milliseconds 400;@(Get-Content (Join-Path $data native-state.txt) -ErrorAction SilentlyContinue|Where-Object{$_ -match '^tab='}).Count}
function Start-Shell{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;if((Wait-Window $script:p 30) -eq [IntPtr]::Zero){throw 'No window'};Start-Sleep 2}
function Sample($label,$cycle){$script:p.Refresh();$s=Get-TreeStats $script:p.Id;$lat=Latency;$o=[pscustomobject]@{label=$label;cycle=$cycle;minute=[math]::Round(((Get-Date)-$started).TotalMinutes,1);privateMB=$s.privateMB;processes=$s.processes;handles=$script:p.HandleCount;threads=$script:p.Threads.Count;shellWsMB=[math]::Round($script:p.WorkingSet64/1MB,1);cpuSeconds=$s.cpuSeconds;responding=$script:p.Responding;cmdLatencyMs=$lat;tabs=(TabCount)};$series.Add($o);Save $false;$o}
try{
 Start-Shell;Ev 'started';$null=Sample 'start' 0
 $cycle=0
 while(((Get-Date)-$started).TotalMinutes -lt $DurationMinutes){
  $cycle++;Ev "cycle $cycle begins"
  $urls=@("$base/p/a","$base/big","$base/p/b","$base/redir","$base/err500","$base/slow","$base/drip","http://127.0.0.1:$deadPort/","$base/half","$base/reset","$base/loop")
  $batch=@();foreach($i in 0..7){$batch+='new-tab';$batch+="navigate-active:$($urls[$rng.Next($urls.Count)])?c=$cycle&i=$i"}
  $batch+='new-tab';$batch+="navigate-active:$base/media"
  if(-not $NoPublic){foreach($u in ($public|Get-Random -Count 3)){$batch+='new-tab';$batch+="navigate-active:$u"}}
  Cmd ($batch -join "`n");Start-Sleep -Seconds 25
  $n=TabCount;$mediaIdx=-1;Cmd "media:toggle:$($n-($(if($NoPublic){1}else{4})))";$mediaIdx=$n-($(if($NoPublic){1}else{4}));Cmd "mute:$mediaIdx"
  # rapid operations in bursts, with downloads (one cancelled) in between
  foreach($burst in 1..3){$ops=@();for($i=0;$i -lt 25;$i++){$k=$rng.Next($n);switch($rng.Next(8)){0{$ops+="select:$k"}1{$ops+="navigate-active:$($urls[$rng.Next($urls.Count)])?r=$i"}2{$ops+="suspend:$k"}3{$ops+="pin:$k"}4{$ops+="unpin:$k"}5{$ops+='zoom:in'}6{$ops+="mute:$k"}7{$ops+="select:$k";$ops+="navigate-active:$base/p/x$i"}}}
   Cmd ($ops -join "`n");Start-Sleep -Seconds 10
   if($burst -eq 1){Cmd "navigate-active:$base/download.bin?mb=20";Start-Sleep -Seconds 3;Cmd 'download-cancel:0'}
   if($burst -eq 2){Cmd "navigate-active:$base/download.bin?mb=15"}
   Start-Sleep -Seconds 12}
  $null=Sample 'peak' $cycle
  # cleanup to the equivalent point
  $n=TabCount;for($i=0;$i -lt $n;$i++){try{Cmd "unpin:$i"}catch{}};Cmd 'zoom:reset'
  $n=TabCount;if($n -gt 1){$cl=@();for($i=$n-1;$i -ge 1;$i--){$cl+="close:$i"};Cmd ($cl -join "`n")};Start-Sleep -Seconds 5
  Cmd 'downloads-clear';Cmd "navigate-active:$base/p/home$cycle";Start-Sleep -Seconds 40
  $o=Sample 'clean' $cycle;Ev "cycle $cycle clean: $($o.privateMB) MB, $($o.processes) proc, $($o.handles) handles, $($o.tabs) tab(s), latency $($o.cmdLatencyMs) ms, responding=$($o.responding)"
  if($o.tabs -ne 1){Ev "WARNING: expected 1 tab after cleanup, saw $($o.tabs)"}
  if($cycle % $RestartEvery -eq 0){
   Cmd 'new-tab';Cmd "navigate-active:$base/p/r1";Cmd 'new-tab';Cmd "navigate-active:$base/big?r";Start-Sleep -Seconds 3
   Stop-NativeFixture $script:p $data;$ex=$script:p.HasExited;Start-Shell;$rt=TabCount;Ev "restart after cycle ${cycle}: clean exit=$ex, restored tabs=$rt (expected 3)";if($rt -ne 3){Ev 'WARNING: restore count differs'}
   Cmd 'close:2';Cmd 'close:1';Start-Sleep -Seconds 2}
 }
 $null=Sample 'end' $cycle;Ev "finished after $cycle cycles"
}catch{$failure=$_.Exception.Message;Ev "FAILURE: $failure"}finally{
 if($script:p -and -not $script:p.HasExited){try{Stop-NativeFixture $script:p $data}catch{}};[SoakServer]::Stop();Save $true
}
$series|Where-Object{$_.label -eq 'clean'}|Format-Table cycle,minute,privateMB,processes,handles,threads,shellWsMB,cmdLatencyMs,responding,tabs -Auto
$events|Select-Object -Last 8
