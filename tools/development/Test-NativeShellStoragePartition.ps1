[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$Strict)
# Partitioned cookies (CHIPS), partitioned third-party storage and Storage Access API (no-gesture) behavior in the real shell.
# Three distinct SITES on loopback (IP hosts are each their own site; ports alone would be the same site): top-level T1=127.0.0.1,
# T2=127.0.0.2, embedded third party X=127.0.0.3. All are potentially trustworthy (secure-context) origins, so Secure/SameSite=None/
# Partitioned cookies and the Storage Access API are available over http on loopback.
# Expected, established from Chromium's published behavior (CHIPS: a Partitioned cookie is keyed by top-level site and only sent in
# that partition; storage partitioning: third-party localStorage is keyed by (top-level site, embedded origin); hasStorageAccess()
# is false and requestStorageAccess() without a user gesture rejects). ASSERTED: those platform guarantees as seen through Raijin.
# RECORDED only (engine/tracking policy, not a Raijin guarantee): whether an UNpartitioned SameSite=None third-party cookie is sent.
# Raijin's own policy asserted: normal/private separation, persistence across restart, removal by "Cookies and site storage" clear.
# NOT driven: requestStorageAccess() WITH a user gesture / the engine's grant prompt (needs real pointer input inside the frame).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not('PartServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;using System.Collections.Concurrent;
public static class PartServer{
 static TcpListener[] ls; public static ConcurrentQueue<string> Log=new ConcurrentQueue<string>(); static int port;
 public static void Start(int p){port=p;ls=new TcpListener[]{new TcpListener(IPAddress.Parse("127.0.0.1"),p),new TcpListener(IPAddress.Parse("127.0.0.2"),p),new TcpListener(IPAddress.Parse("127.0.0.3"),p)};foreach(var l in ls){l.Start();var q=l;var t=new Thread(()=>{while(true){TcpClient c;try{c=q.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();}}
 public static void Stop(){foreach(var l in ls){try{l.Stop();}catch{}}}
 const string Widget="<title>w</title><script>(async()=>{var q=new URLSearchParams(location.search);var top=q.get('top');var o={top:top,dc:document.cookie,ls:localStorage.getItem('k')};try{o.has=document.hasStorageAccess?String(await document.hasStorageAccess()):'noapi'}catch(e){o.has='err:'+e.name}try{await document.requestStorageAccess();o.req='granted'}catch(e){o.req='rejected:'+(e&&e.name)}try{localStorage.setItem('k','ls-'+top)}catch(e){}await fetch('/report?'+new URLSearchParams(o),{cache:'no-store'});})()</script>";
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h,cookie="";string host="";while((h=r.ReadLine())!=null&&h.Length>0){if(h.StartsWith("Cookie:",StringComparison.OrdinalIgnoreCase))cookie=h.Substring(7).Trim();if(h.StartsWith("Host:",StringComparison.OrdinalIgnoreCase))host=h.Substring(5).Trim();}
  var p=line.Split(' ')[1];string extra="",body="<title>x</title>";
  if(p.StartsWith("/top")){var who=host.Split(':')[0];body="<title>top-"+who+"</title><iframe src='http://127.0.0.3:"+port+"/widget?top="+who+"'></iframe>";}
  else if(p.StartsWith("/widget")){var top=System.Web.HttpUtility.ParseQueryString(p.Contains("?")?p.Substring(p.IndexOf('?')+1):"")["top"]??"firstparty";extra="Set-Cookie: part="+top+"; Partitioned; SameSite=None; Secure; Path=/; Max-Age=3600\r\nSet-Cookie: unpart="+top+"; SameSite=None; Secure; Path=/; Max-Age=3600\r\n";body=Widget;Log.Enqueue("WIDGET top="+top+" host="+host+" cookieHeader=["+cookie+"]");}
  else if(p.StartsWith("/report")){Log.Enqueue("REPORT "+System.Web.HttpUtility.UrlDecode(p.Substring(p.IndexOf('?')+1))+" cookieHeader=["+cookie+"]");body="ok";}
  var b=Encoding.UTF8.GetBytes(body);var head=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n"+extra+"Content-Length: "+b.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(head,0,head.Length);s.Write(b,0,b.Length);}}catch{}}
 public static string[] Drain(){var o=new System.Collections.Generic.List<string>();string x;while(Log.TryDequeue(out x))o.Add(x);return o.ToArray();}
}
"@ -ReferencedAssemblies System.Web}
$port=(& { $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$pp=$l.LocalEndpoint.Port;$l.Stop();$pp })
[PartServer]::Start($port)
$T1="http://127.0.0.1:$port";$T2="http://127.0.0.2:$port";$X="http://127.0.0.3:$port"
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-partition-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
[IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=$(if($Strict){'true'}else{'false'})`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`n")
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null
$rt=try{(Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction Stop).pv}catch{'unknown'}
function Check($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v});if(!$ok){throw "Failed: $n ($v)"}}
function Note($n,$v){$checks.Add(@{name=$n;success=$true;value=$v})}
function Cmd($t,[int]$s=10){$f=Join-Path $data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$t);for($i=0;$i -lt $s*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $t"};Start-Sleep -Milliseconds 300}
function Start-Shell([switch]$Private){$a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$a+='--private'};$script:p=Start-Process $NativeExe -ArgumentList $a -PassThru;for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}};Start-Sleep 1}
function Stop-Shell{Stop-NativeFixture $script:p $data;[void]$script:p.WaitForExit(15000)}
# Loads a top-level page with the embedded widget and returns the widget's own REPORT line and the server-side cookie header it carried.
function Visit($url){[void][PartServer]::Drain();Cmd "navigate-active:$url";$rep=$null;$wid=$null;$all=@();for($i=0;$i -lt 80 -and !$rep;$i++){Start-Sleep -Milliseconds 250;$all+=[PartServer]::Drain();$rep=$all|Where-Object{$_ -like 'REPORT*'}|Select-Object -Last 1};$wid=$all|Where-Object{$_ -like 'WIDGET*'}|Select-Object -Last 1;[pscustomobject]@{report=$rep;widget=$wid}}
function Field($line,$name){if($line -match "(?:^|[ &])$name=([^ &]*)"){if($Matches[1] -eq 'null'){$null}else{$Matches[1]}}else{$null}}
# What the server received in the Cookie header of the frame request: the exact state BEFORE the response set anything.
function Hdr($v){if($v.widget -match 'cookieHeader=\[(.*)\]'){$Matches[1]}else{'NOREQUEST'}}
function Dc($v){ if($null -eq $v){return 'MISSING'}; $v.Trim() }
try{
 Note 'installed WebView2 runtime' $rt;Note 'tracking setting under test' $(if($Strict){'Strict'}else{'default (strictTracking=false)'})
 Start-Shell
 # 1. First embed under T1: nothing yet; then the widget sets partitioned cookie, unpartitioned cookie, and storage.
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'T1 first visit: the embedded third party starts with no cookies (request header) and no storage' ((Hdr $v) -eq '' -and [string]::IsNullOrEmpty($lsv)) "ls=[$lsv] widget=$($v.widget)"
 $firstHas=Field $v.report 'has';$firstReq=Field $v.report 'req'
 Note 'RECORDED: Storage Access API on first embed (no gesture), default tracking setting' "hasStorageAccess=$firstHas requestStorageAccess=$firstReq"
 # 2. Same embedded third party under a different top-level SITE T2.
 $v=Visit "$T2/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls';$hdr=$v.report
 Check 'CHIPS: the Partitioned cookie set under T1 is NOT visible to the same third party under T2 (document.cookie)' ($dc -notmatch '(?<![a-z])part=127\.0\.0\.1') "dc=[$dc]"
 Check 'CHIPS: the Partitioned cookie set under T1 is NOT sent in the T2 frame request (server-side Cookie header)' ($v.widget -notmatch '(?<![a-z])part=127\.0\.0\.1') $v.widget
 Check 'Storage partitioning: third-party localStorage written under T1 is NOT visible under T2' ([string]::IsNullOrEmpty($lsv)) "ls=[$lsv]"
 $sentUn=($v.widget -match 'unpart=127\.0\.0\.1')
 $un=if($sentUn){'sent across top-level sites (engine allows third-party cookies; not a Raijin guarantee)'}else{'not sent (blocked by engine/tracking policy)'}
 Note 'RECORDED: unpartitioned SameSite=None third-party cookie across top-level sites' "$un; widgetHeader=$($v.widget)"
 $has2=Field $v.report 'has';$req2=Field $v.report 'req'
 Check 'Storage Access API: hasStorageAccess() agrees with whether the unpartitioned cookie is actually sent (true <=> sent)' (($has2 -eq 'true') -eq $sentUn) "hasStorageAccess=$has2 unpartitionedSent=$sentUn"
 Check 'Storage Access API: requestStorageAccess() without a user gesture never grants access that is not already present' ($sentUn -or $req2 -like 'rejected:*') "request=$req2 alreadyHadAccess=$sentUn"
 # 3. Back under T1: the T1 partition is intact and holds only T1's values.
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'CHIPS: back under T1 the T1 partitioned cookie is present and T2''s is not' ($dc -match '(?<![a-z])part=127\.0\.0\.1' -and $dc -notmatch '(?<![a-z])part=127\.0\.0\.2') "dc=[$dc]"
 Check 'Storage partitioning: back under T1 the T1 value is present, not the T2 value' ($lsv -eq 'ls-127.0.0.1') "ls=[$lsv]"
 # 4. The third party as a top-level page (first-party context) sees neither its partitioned cookie nor its embedded storage.
 [void][PartServer]::Drain();Cmd "navigate-active:$X/widget?top=firstparty";$rep=$null;$all=@();for($i=0;$i -lt 80 -and !$rep;$i++){Start-Sleep -Milliseconds 250;$all+=[PartServer]::Drain();$rep=$all|Where-Object{$_ -like 'REPORT*'}|Select-Object -Last 1}
 $wid=$all|Where-Object{$_ -like 'WIDGET*'}|Select-Object -First 1;$dc=Dc (Field $rep 'dc');$lsv=Field $rep 'ls'
 Check 'first-party context: the partitioned cookie is not sent to the same site as a top-level page' ($wid -notmatch '(?<![a-z])part=127\.0\.0\.[12]') $wid
 Check 'first-party context: embedded-partition localStorage is not visible at top level' ([string]::IsNullOrEmpty($lsv)) "ls=[$lsv]"
 # 5. Persistence: restart the normal profile.
 Stop-Shell;Start-Shell
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'persistence: the partitioned cookie and partitioned storage survive a normal restart (Raijin keeps cookies unless cleared)' ($dc -match '(?<![a-z])part=127\.0\.0\.1' -and $lsv -eq 'ls-127.0.0.1') "dc=[$dc] ls=[$lsv]"
 $v=Visit "$T2/top";$dc2=Dc (Field $v.report 'dc')
 Check 'persistence: the T2 partition still holds only its own values after restart' ($dc2 -notmatch '(?<![a-z])part=127\.0\.0\.1') "dc=[$dc2]"
 Stop-Shell
 # 6. Private window on the same data folder: nothing from the normal profile, and nothing leaks back.
 Start-Shell -Private
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'private/normal: a private window sends no normal partitioned/unpartitioned cookie and sees no storage' ((Hdr $v) -eq '' -and [string]::IsNullOrEmpty($lsv)) "ls=[$lsv] widget=$($v.widget)"
 Stop-Shell
 Start-Shell -Private
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'private cleanup: the next private window does not see the previous private partition' ((Hdr $v) -eq '' -and [string]::IsNullOrEmpty($lsv)) "ls=[$lsv] widget=$($v.widget)"
 Stop-Shell
 # 7. Clear "Cookies and site storage" removes the partitioned data as well.
 Start-Shell
 $v=Visit "$T1/top";$dcBefore=Dc (Field $v.report 'dc')
 Check 'precondition: normal profile still has the T1 partition before clearing' ($dcBefore -match '(?<![a-z])part=127\.0\.0\.1') "dc=[$dcBefore]"
 Cmd 'clear-data:128';Start-Sleep -Seconds 3
 $v=Visit "$T1/top";$dc=Dc (Field $v.report 'dc');$lsv=Field $v.report 'ls'
 Check 'cleanup: clearing cookies and site storage removes the partitioned cookie, unpartitioned cookie and partitioned storage' ((Hdr $v) -eq '' -and [string]::IsNullOrEmpty($lsv)) "ls=[$lsv] widget=$($v.widget)"
 Stop-Shell
}catch{$failure=$_.Exception.Message;throw}finally{
 if($script:p -and -not $script:p.HasExited){Stop-NativeFixture $script:p $data};[PartServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;webview2Runtime=$rt;failure=$failure;checks=$checks.ToArray();scope='Three distinct loopback sites (127.0.0.1/.2/.3), secure-context loopback origins, owned disposable profile. Not driven: requestStorageAccess() with a user gesture and the engine grant prompt; unpartitioned third-party cookies are recorded, not asserted.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -Wrap




