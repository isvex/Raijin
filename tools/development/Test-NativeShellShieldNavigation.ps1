[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Launches=6)
# Links clicked inside a page while a new profile registers its WebSocket Shield must load (ADR 0102): a page keeps clicking its own
# link at varying moments (every tenth hop posts a form, which must be sent exactly once and never as a plain load). Registering a
# later ruleset drops nothing (654 registrations, 2,767 pages, 2026-12-21), so each launch uses a new profile. Loopback, no keystrokes.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @"
using System;using System.Collections.Concurrent;using System.IO;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;
public static class SnServer{
 public static ConcurrentDictionary<string,int> Seen=new ConcurrentDictionary<string,int>();public static long Last;public static int Hop;public static int NoReferer;public static string Root="";
 // The engine stops a page that goes on by itself 200 times within seconds, so the quick clicks start with the registration (its folder).
 static bool Registering(){try{return Directory.Exists(Root)&&Directory.GetDirectories(Root,"shield-*").Length>0;}catch{return false;}}
 static TcpListener l;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start(64);var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}
  ThreadPool.QueueUserWorkItem(_=>{try{using(c){var s=c.GetStream();s.ReadTimeout=20000;var r=new StreamReader(s);var line=r.ReadLine();if(string.IsNullOrEmpty(line))return;string x,referer="";while(!string.IsNullOrEmpty(x=r.ReadLine())){if(x.StartsWith("Referer:"))referer=x;}
   var p=line.Split(' ')[0]+" "+line.Split(' ')[1];Seen.AddOrUpdate(p,1,(k,v)=>v+1);string body="<!doctype html><title>other</title><link rel=icon href=data:,>";
   if(p.Contains("/hop/")){int n=int.Parse(p.Substring(p.LastIndexOf('/')+1));Interlocked.Exchange(ref Last,DateTime.UtcNow.Ticks);Hop=n;if(n%1000>1&&referer=="")Interlocked.Increment(ref NoReferer);
    int next=n+1;int wait=Registering()?n%5:60+n%40;string go=next%10==0?"<form method=post action='/hop/"+next+"'><input name=a value=1></form><script>addEventListener('load',()=>setTimeout(()=>document.forms[0].submit(),"+(wait)+"))</script>":"<a href='/hop/"+next+"'>next</a><script>addEventListener('load',()=>setTimeout(()=>document.links[0].click(),"+(wait)+"))</script>";
    body="<!doctype html><title>hop"+n+"</title><link rel=icon href=data:,>"+go;}
   var b=Encoding.UTF8.GetBytes(body);var h=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: "+b.Length+"\r\nConnection: close\r\n\r\n");s.Write(h,0,h.Length);s.Write(b,0,b.Length);}}catch{}});}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){l.Stop();}
}
"@
$port=[SnServer]::Start();$checks=[Collections.Generic.List[object]]::new();$failure=$null;$process=$null;$lost=[Collections.Generic.List[string]]::new();$forms=0
$registered=0;$restarted=0;$hops=0;$dataFolders=@()
try{
 for($n=1;$n -le $Launches;$n++){
  $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-shieldnav-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data);[SnServer]::Root=Join-Path $data WebSocketShield
  $process=Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
  if((Wait-Window $process 20) -eq [IntPtr]::Zero){throw 'Owned HWND not found.'}
  $start=$n*1000;Send-NativeCommand $process $data "navigate-active:http://localhost:$port/hop/$start";for($i=0;$i -lt 200 -and [SnServer]::Hop -lt $start;$i++){Start-Sleep -Milliseconds 50}
  $marker=Join-Path $data 'WebSocketShield/active.txt';$until=(Get-Date).AddSeconds(15);$after=$null
  while((Get-Date) -lt $until){
   if(!$after -and (Test-Path $marker)){$after=[SnServer]::Hop;$registered++}
   if($after -and [SnServer]::Hop -ge $after+6){break} # still clicking after the registration
   if(([DateTime]::UtcNow.Ticks-[SnServer]::Last)/1e4 -gt 3000){break}
   Start-Sleep -Milliseconds 40}
  $h=[SnServer]::Hop;$hops+=$h-$start
  if(([DateTime]::UtcNow.Ticks-[SnServer]::Last)/1e4 -gt 2500){if(($h+1)%10 -eq 0){$forms++}else{$lost.Add("launch $n after page $($h-$start)")}}
  [void]$process.CloseMainWindow();if(!$process.WaitForExit(15000)){Stop-Process -Id $process.Id -Force};$process=$null
  $restarted+=@(Get-Content (Join-Path $data security-checks.txt) -ErrorAction Ignore|Where-Object{$_ -eq 'dropped-load-restarted=true'}).Count
 }
 $checks.Add(@{name='the shield was registered while links were clicked';success=($registered -eq $Launches);value="$registered of $Launches launches, $hops pages"})
 $checks.Add(@{name='no clicked link is lost';success=($lost.Count -eq 0);value="$($lost.Count) lost, $restarted dropped by the engine and started again: $($lost -join '; ')"})
 $twice=@([SnServer]::Seen.GetEnumerator()|Where-Object{$_.Key -like 'POST*' -and $_.Value -gt 1})
 $checks.Add(@{name='no form is posted twice';success=($twice.Count -eq 0);value="$($twice.Count) twice; $forms form(s) dropped by the engine and left to the person"})
 $wrong=@([SnServer]::Seen.Keys|Where-Object{$_ -match '^GET .*/hop/\d+0$' -and $_ -notmatch '000$'})
 $checks.Add(@{name='no form is sent as a plain page load';success=($wrong.Count -eq 0);value=($wrong -join ', ')})
 $checks.Add(@{name='links still say which page they came from';success=([SnServer]::NoReferer -eq 0);value="$([SnServer]::NoReferer) without"})
 $bad=@($checks|?{!$_.success});if($bad.Count){$failure="Failed: $($bad[0].name) ($($bad[0].value))"}
}catch{$failure=$_.Exception.Message}finally{if($process -and !$process.HasExited){[void]$process.CloseMainWindow();if(!$process.WaitForExit(15000)){Stop-Process -Id $process.Id -Force}};[SnServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure;scope='Owned profile and loopback server; no external site.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output -Encoding utf8}
$checks|ForEach-Object{"$($_.success) $($_.name): $($_.value)"};if($failure){throw $failure}
