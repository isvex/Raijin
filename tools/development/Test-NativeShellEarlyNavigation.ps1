[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Launches=6,[string]$HelperExe='')
# An address entered in the first seconds of a new profile must always load, also while the WebSocket Shield extension is being
# registered (that makes the engine rebuild its network path, which dropped a navigation starting at that moment; 0.10.235).
# Each launch: owned fresh profile, loopback server, one address after another through the address bar's own Enter handler.
# Then the same profile again, with the shield already registered. An address whose request never arrives is lost.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @"
using System;using System.Collections.Concurrent;using System.IO;using System.Net;using System.Net.Sockets;using System.Runtime.InteropServices;using System.Text;using System.Threading;
public static class EnWin{
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
}
public static class EnServer{
 public static ConcurrentDictionary<string,int> Seen=new ConcurrentDictionary<string,int>();static TcpListener l;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start(64);var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}
  ThreadPool.QueueUserWorkItem(_=>{try{using(c){var s=c.GetStream();s.ReadTimeout=20000;var r=new StreamReader(s);var line=r.ReadLine();if(string.IsNullOrEmpty(line))return;string x;while(!string.IsNullOrEmpty(x=r.ReadLine())){}
   var p=line.Split(' ')[1];Seen.AddOrUpdate(p,1,(k,v)=>v+1);var b=Encoding.UTF8.GetBytes("<!doctype html><title>"+p.Trim('/')+"</title><link rel=icon href=data:,>");
   var h=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: "+b.Length+"\r\nConnection: close\r\n\r\n");s.Write(h,0,h.Length);s.Write(b,0,b.Length);}}catch{}});}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){l.Stop();}
}
"@
$port=[EnServer]::Start();$base="http://127.0.0.1:$port";$checks=[Collections.Generic.List[object]]::new();$lost=[Collections.Generic.List[string]]::new();$failure=$null;$process=$null
$sent=@{fresh=0;again=0};$dropped=@{fresh=0;again=0};$registered=0;$refreshed=0
function Enter-Address($h,$text){$edit=[EnWin]::GetDlgItem($h,1);[void][EnWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,$text);[void][EnWin]::PostMessageW($edit,0x100,[IntPtr]0x0D,[IntPtr]::Zero);[void][EnWin]::PostMessageW($edit,0x101,[IntPtr]0x0D,[IntPtr]::Zero)}
function Wait-Seen($path,$ms){$until=[DateTime]::UtcNow.AddMilliseconds($ms);while([DateTime]::UtcNow -lt $until){if([EnServer]::Seen.ContainsKey($path)){return $true};Start-Sleep -Milliseconds 5};$false}
try{
 for($n=1;$n -le $Launches;$n++){
  $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-early-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
  foreach($arm in 'fresh','again'){
   $process=Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
   $h=Wait-Window $process 20;if($h -eq [IntPtr]::Zero){throw 'Owned HWND not found.'}
   $first="/n$n-$arm-0";Enter-Address $h "$base$first";if(!(Wait-Seen $first 20000)){throw "The first address of launch $n ($arm) never loaded."}
   $until=[DateTime]::UtcNow.AddSeconds(4);$i=0;$before=$first
   while([DateTime]::UtcNow -lt $until){$i++;$path="/n$n-$arm-$i";$hits=[EnServer]::Seen[$before];$at=[DateTime]::UtcNow;Enter-Address $h "$base$path";$sent[$arm]++
    $ok=Wait-Seen $path 2500
    # Without keyboard focus in the bar (the test never takes it) the page's own address may replace the text before Enter is handled:
    # the previous page is then requested again. That is the fixture, not a lost navigation.
    if(!$ok -and [EnServer]::Seen[$before] -gt $hits){$refreshed++;continue}
    $before=$path
    if(!$ok){$dropped[$arm]++;$folder=Get-ChildItem (Join-Path $data WebSocketShield) -Directory -Filter 'shield-*' -ErrorAction Ignore|Select-Object -First 1
     $gap=if($folder){[int]($at-$folder.CreationTimeUtc).TotalMilliseconds}else{'none'};$lost.Add("launch $n $arm $path, entered $gap ms after the shield folder was made")}}
   # Registration waits for loading pages (at most 10 s), so it may only happen once the entries stop.
   if($arm -eq 'fresh'){for($k=0;$k -lt 60 -and !(Test-Path (Join-Path $data 'WebSocketShield/active.txt'));$k++){Start-Sleep -Milliseconds 250}}
   if($arm -eq 'fresh' -and (Test-Path (Join-Path $data 'WebSocketShield/active.txt'))){$registered++}
   [void]$process.CloseMainWindow();if(!$process.WaitForExit(20000)){Stop-Process -Id $process.Id -Force};$process=$null;Start-Sleep -Milliseconds 700
  }
 }
 $checks.Add(@{name='the shield was registered on every new profile';success=($registered -eq $Launches);value="$registered of $Launches"})
 $checks.Add(@{name='no address is lost on a new profile';success=($dropped.fresh -eq 0);value="$($dropped.fresh) of $($sent.fresh) lost: $($lost -join '; ')"})
 $checks.Add(@{name='no address is lost with the shield already registered';success=($dropped.again -eq 0);value="$($dropped.again) of $($sent.again) lost; $refreshed entries in all were replaced by the page address before Enter (not counted)"})
 $bad=@($checks|?{!$_.success});if($bad.Count){$failure="Failed: $($bad[0].name) ($($bad[0].value))"}
}catch{$failure=$_.Exception.Message}finally{if($process -and !$process.HasExited){Stop-Process -Id $process.Id -Force -ErrorAction Ignore};[EnServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;launches=$Launches;checks=$checks.ToArray();failure=$failure;scope='Owned profiles and loopback server; no external site.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output -Encoding utf8}
$checks|ForEach-Object{"$($_.success) $($_.name): $($_.value)"};if($failure){throw $failure}
