[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Iterations=8,[string[]]$Scenarios=@('normal-close','browser-crash'))
# Restore after a normal close and after a WebView2 browser-process crash, one iteration = one fresh owned profile. Separates the outcomes
# that the BrowserCrash suite's single "fresh request" oracle mixes together (it saw no request in 1 of 15 runs although the profile looked right):
#  R1  the same profile reopens with the expected tabs: session file lists both URLs, the shell lists 2 tabs, the previously selected tab is active
#  R2  the selected tab's page is usable: its title renders (title comes from the served document, which carries a per-iteration token)
#  R3  a fresh server request for the restored pages arrived during restore (the original BrowserCrash oracle, recorded with latency; intended
#      behavior: the selected tab loads on reopen, the other tab is lazy, both pages are served no-store)
#  R4  an explicit navigation to a unique URL reaches the server and renders its unique title
# The stand-in server records every request in memory with a monotonic timestamp (no file append that a reader could race), so a missing
# request is a real absence, not a lost log line. Owned disposable profiles and loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not('RcServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;using System.Collections.Generic;using System.Diagnostics;
public static class RcServer{
 static TcpListener l; static readonly object gate=new object(); public static List<string> Log=new List<string>(); static Stopwatch sw=Stopwatch.StartNew();
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 public static long Now(){return sw.ElapsedMilliseconds;}
 public static string[] Since(long from){lock(gate){var o=new List<string>();foreach(var s in Log){var p=s.Split(' ');if(long.Parse(p[0])>=from)o.Add(s);}return o.ToArray();}}
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h;while((h=r.ReadLine())!=null&&h.Length>0){}
  var p=line.Split(' ')[1];lock(gate){Log.Add(sw.ElapsedMilliseconds+" "+p);}
  var title=p.TrimStart('/').Replace('/','-');var b=Encoding.UTF8.GetBytes("<title>T:"+title+"</title><h1>"+title+"</h1>");
  var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: "+b.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(hd,0,hd.Length);s.Write(b,0,b.Length);}}catch{}}
}
"@}
$port=[RcServer]::Start();$base="http://127.0.0.1:$port"
$checks=[Collections.Generic.List[object]]::new();$runs=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null
function Rec($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v})}
function Launch($data){$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;if((Wait-Window $script:p 25) -eq [IntPtr]::Zero){throw 'Owned HWND not found.'};$script:p}
function Title{$script:p.Refresh();($script:p.MainWindowTitle -replace ' - Raijin$','')}
function Wait-Title($like,$sec){for($i=0;$i -lt $sec*10;$i++){if((Title) -like $like){return $true};Start-Sleep -Milliseconds 100};$false}
function State($data){Send-NativeCommand $script:p $data 'state';Start-Sleep -Milliseconds 500;@(Get-Content (Join-Path $data native-state.txt) -ErrorAction SilentlyContinue|Where-Object{$_ -match '^tab='}|ForEach-Object{$m=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$m[$k]=$v};[pscustomobject]$m})}
function SessionUrls($data){$f=Join-Path $data native-session.v1;if(Test-Path $f){@(Get-Content $f|Where-Object{$_ -like "tab`t*"}|ForEach-Object{($_ -split "`t")[5]})}else{@()}}
try{
 foreach($scenario in $Scenarios){
  for($it=1;$it -le $Iterations;$it++){
   $tok="$($scenario.Substring(0,1))$it"+[guid]::NewGuid().ToString('N').Substring(0,5)
   $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-restore-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
   $rec=[ordered]@{scenario=$scenario;iteration=$it;token=$tok}
   try{
    Launch $data|Out-Null
    Send-NativeCommand $script:p $data "navigate-active:$base/first-$tok`nnew-tab`nnavigate-active:$base/second-$tok"
    $null=Wait-Title "T:second-$tok" 15;Start-Sleep -Seconds 3
    if($scenario -eq 'browser-crash'){
     $browser=@();for($i=0;$i -lt 75 -and $browser.Count -eq 0;$i++){Send-NativeCommand $script:p $data 'state';Start-Sleep -Milliseconds 300
      $line=Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue|Where-Object{$_ -match '^browserFailure='}
      if($line -match 'browserPid=([0-9]+)' -and [int]$Matches[1] -ne 0){$browser=@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'"|Where-Object{[int]$_.ProcessId -eq [int]$Matches[1] -and $_.CommandLine -notmatch '--type=' -and $_.CommandLine.Contains($data)})}
      if($browser.Count -eq 0){Start-Sleep -Milliseconds 100}}
     $rec.browserFound=$browser.Count;foreach($b in $browser){Stop-Process -Id $b.ProcessId -Force};Start-Sleep -Seconds 4}
    [void]$script:p.CloseMainWindow();[void]$script:p.WaitForExit(15000);$rec.closedCleanly=$script:p.HasExited;if(-not $script:p.HasExited){Stop-NativeFixture $script:p $data}
    $rec.sessionUrls=(SessionUrls $data) -join ' | '
    # --- reopen
    $mark=[RcServer]::Now();Launch $data|Out-Null
    $rec.restoreRequests=''
    $got=$false;for($i=0;$i -lt 150 -and -not $got;$i++){$r=[RcServer]::Since($mark);if(@($r|Where-Object{$_ -match "/(first|second)-$tok"}).Count -gt 0){$got=$true};Start-Sleep -Milliseconds 100}
    $rec.freshRequestWithin15s=$got;$fr=@([RcServer]::Since($mark)|Where-Object{$_ -match "/(first|second)-$tok"}|ForEach-Object{[long]($_ -split ' ')[0]}|Sort-Object|Select-Object -First 1);$rec.firstRequestLatencyMs=if($fr.Count){$fr[0]-$mark}else{$null};$first4=@([RcServer]::Since($mark)|Where-Object{$_ -match "/(first|second)-$tok"}|Where-Object{([long]($_ -split ' ')[0]) -le $mark+4500}).Count -gt 0;$rec.originalOracle4s=$first4
    $null=Wait-Title "T:second-$tok" 15;$rec.titleAfterRestore=Title
    $st=State $data;$rec.tabs=$st.Count;$rec.activeIndex=@($st|ForEach-Object{$_.active}).IndexOf('true');$rec.deferred=($st|ForEach-Object{$_.deferred}) -join ','
    $rec.restoreRequests=([RcServer]::Since($mark)|Where-Object{$_ -match "-$tok"}) -join ' ; '
    # --- explicit navigation to a unique URL
    $m2=[RcServer]::Now();Send-NativeCommand $script:p $data "navigate-active:$base/unique-$tok";$ok2=Wait-Title "T:unique-$tok" 15
    $rec.uniqueRequest=@([RcServer]::Since($m2)|Where-Object{$_ -match "/unique-$tok"}).Count -ge 1;$rec.uniqueRendered=$ok2;$rec.titleAfterUnique=Title
    Stop-NativeFixture $script:p $data
    $r1=($st.Count -eq 2 -and $rec.activeIndex -eq 1 -and $rec.sessionUrls -like "*first-$tok*" -and $rec.sessionUrls -like "*second-$tok*");$r2=($rec.titleAfterRestore -eq "T:second-$tok")
    $rec.R1_tabsRestored=$r1;$rec.R2_selectedPageUsable=$r2;$rec.R3_freshRequest=$got;$rec.R4_uniqueNavigation=($rec.uniqueRequest -and $ok2)
   }catch{$rec.error=$_.Exception.Message;if($script:p -and -not $script:p.HasExited){try{Stop-NativeFixture $script:p $data}catch{}}}
   $runs.Add([pscustomobject]$rec)
  }
 }
 foreach($sc in $Scenarios){$g=@($runs|Where-Object{$_.scenario -eq $sc})
  Rec "${sc}: R1 same profile reopens with both tabs, the selected tab active, URLs in the session" (@($g|Where-Object{$_.R1_tabsRestored}).Count -eq $g.Count) "$(@($g|Where-Object{$_.R1_tabsRestored}).Count)/$($g.Count)"
  Rec "${sc}: R2 the selected tab's page renders after restore (title from the served document)" (@($g|Where-Object{$_.R2_selectedPageUsable}).Count -eq $g.Count) "$(@($g|Where-Object{$_.R2_selectedPageUsable}).Count)/$($g.Count)"
  Rec "${sc}: R3 a fresh request for a restored page reaches the server within 15 s (restore loads the selected tab)" (@($g|Where-Object{$_.R3_freshRequest}).Count -eq $g.Count) "$(@($g|Where-Object{$_.R3_freshRequest}).Count)/$($g.Count); within 4.5 s (original oracle): $(@($g|Where-Object{$_.originalOracle4s}).Count)/$($g.Count)"
  Rec "${sc}: R4 explicit navigation to a unique URL reaches the server and renders" (@($g|Where-Object{$_.R4_uniqueNavigation}).Count -eq $g.Count) "$(@($g|Where-Object{$_.R4_uniqueNavigation}).Count)/$($g.Count)"
  Rec "${sc}: no iteration errored" (@($g|Where-Object{$_.error}).Count -eq 0) "errors=$(@($g|Where-Object{$_.error}).Count)"}
}catch{$failure=$_.Exception.Message}finally{
 if($script:p -and -not $script:p.HasExited){try{Stop-NativeFixture $script:p $data}catch{}};[RcServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;iterations=$Iterations;checks=$checks.ToArray();runs=$runs.ToArray();scope='Owned disposable profiles, loopback server with in-memory request log. Records each outcome separately; a miss keeps its full evidence in runs[].'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -Wrap
