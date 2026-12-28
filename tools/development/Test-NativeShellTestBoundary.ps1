[CmdletBinding()]
param([Parameter(Mandatory)][string]$NormalExe,[Parameter(Mandatory)][string]$FaultExe,[Parameter(Mandatory)][string]$Output)
# Boundary of the owned test channel, proven by actually invoking both builds (owned disposable profiles, loopback only).
#  A  normal build, NO --test-open-file: a command file dropped in the data folder is never read (no state files appear, the file stays).
#  B  normal build WITH the flag: the observational/UI commands work (the channel the suites use), but the commands that skip a review or
#     confirmation (ext-add, clear-data), the forced update check and the RAIJIN_TEST_* endpoint override do NOTHING.
#  C  fault-injection build WITH the flag: the same invocations take effect (so B is the boundary, not a broken fixture).
#  D  argument injection through the registered link handler: the normal build refuses `--open-url <link>` followed by any further argument
#     (exit code 2, no window, no request); the fault build keeps accepting owned-profile flags (so the harness can name a disposable profile).
# What is NOT claimed: that a local process running as the same user cannot do harm (it can edit the profile directly), only that no
# webpage, link or command-line argument smuggled through the link handler reaches a trust-skipping action in the normal build.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not('BdServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;using System.Collections.Generic;
public static class BdServer{
 static TcpListener l; static readonly object g=new object(); public static List<string> Log=new List<string>(); public static int Port;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();Port=((IPEndPoint)l.LocalEndpoint).Port;var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 public static string[] Take(){lock(g){var a=Log.ToArray();Log.Clear();return a;}}
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h,cookie="";while((h=r.ReadLine())!=null&&h.Length>0){if(h.StartsWith("Cookie:",StringComparison.OrdinalIgnoreCase))cookie=h.Substring(7).Trim();}
  var p=line.Split(' ')[1];lock(g){Log.Add(p);}string extra="",body="<title>x</title>",type="text/html";
  if(p.StartsWith("/set")){extra="Set-Cookie: bd=secret42; Path=/; Max-Age=3600\r\n";body="<title>set</title>";}
  else if(p.StartsWith("/check")){body="<title>seen:"+(cookie.Contains("bd=secret42")?"yes":"none")+"</title>";}
  else if(p.StartsWith("/api")){body="[]";type="application/json";}
  var b=Encoding.UTF8.GetBytes(body);var hd=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: "+type+"\r\n"+extra+"Content-Length: "+b.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(hd,0,hd.Length);s.Write(b,0,b.Length);}}catch{}}
}
"@}
$port=[BdServer]::Start();$base="http://127.0.0.1:$port"
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null
function Check($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v});if(!$ok){throw "Failed: $n ($v)"}}
function Soft($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v})}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-boundary-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($root)
# a minimal unpacked extension the fixture channel could try to install
$ext=Join-Path $root 'boundary-ext';[void][IO.Directory]::CreateDirectory($ext);[IO.File]::WriteAllText((Join-Path $ext manifest.json),'{"manifest_version":3,"name":"Boundary Ext","version":"1.0"}')
function New-Data{$d=Join-Path $root ('data-'+[guid]::NewGuid().ToString('N').Substring(0,6));[void][IO.Directory]::CreateDirectory($d);$d}
function Launch($exe,$data,[string[]]$flags,$env){$old=@{};foreach($k in $env.Keys){$old[$k]=[Environment]::GetEnvironmentVariable($k);[Environment]::SetEnvironmentVariable($k,$env[$k])}
 try{$pr=Start-Process $exe -ArgumentList (@('--data-dir',('"'+$data+'"'))+$flags) -PassThru}finally{foreach($k in $old.Keys){[Environment]::SetEnvironmentVariable($k,$old[$k])}}
 $script:p=$pr;if((Wait-Window $pr 25) -eq [IntPtr]::Zero){throw 'Owned HWND not found.'};Start-Sleep -Seconds 2;$pr}
function Cmd($data,$text){$f=Join-Path $data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 50 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};-not (Test-Path $f)}
function ExtState($data){Cmd $data 'ext-list'|Out-Null;Start-Sleep -Milliseconds 500;$f=Join-Path $data native-extensions-state.txt;if(Test-Path $f){@(Get-Content $f|Where-Object{$_ -match '^ext=' -and $_ -match ';bundled=false;'}).Count}else{-1}}
function Title{$script:p.Refresh();$script:p.MainWindowTitle}
function Wait-Title($like,$sec){for($i=0;$i -lt $sec*5;$i++){if((Title) -like $like){return $true};Start-Sleep -Milliseconds 200};$false}
function Finish($data){if($script:p -and -not $script:p.HasExited){if(Test-Path (Join-Path $data native-state.txt)){try{Stop-NativeFixture $script:p $data}catch{}};if(-not $script:p.HasExited){[void]$script:p.CloseMainWindow();[void]$script:p.WaitForExit(8000)};if(-not $script:p.HasExited){Stop-Process -Id $script:p.Id -Force}}}
function Exercise($label,$exe,$data,$expectEffects){
 $null=Cmd $data 'state';Start-Sleep -Milliseconds 600
 Check "${label}: the observational channel works (state file written)" (Test-Path (Join-Path $data native-state.txt)) 'native-state.txt'
 $null=Cmd $data "navigate-active:$base/set";$null=Wait-Title 'set*' 8;$null=Cmd $data "navigate-active:$base/check";$seen1=Wait-Title 'seen:yes*' 8
 Check "${label}: UI-equivalent navigation works and the cookie fixture is set" $seen1 (Title)
 # ext-add (installs without the review dialog)
 $before=ExtState $data;$null=Cmd $data "ext-add:$ext";Start-Sleep -Seconds 4;$after=ExtState $data
 Soft "${label}: ext-add: $(if($expectEffects){'installs the extension'}else{'does nothing (no install, no review)'})" ($(if($expectEffects){$after -gt $before}else{$after -eq $before})) "before=$before after=$after"
 # clear-data (deletes cookies and site storage without confirmation)
 $null=Cmd $data 'clear-data:128';Start-Sleep -Seconds 3;$null=Cmd $data "navigate-active:$base/check?again=1";$gone=Wait-Title 'seen:none*' 6;$still=(Title) -like 'seen:yes*'
 Soft "${label}: clear-data: $(if($expectEffects){'clears the cookie'}else{'does nothing (the cookie is still there)'})" ($(if($expectEffects){$gone}else{$still})) "title=$(Title)"
 # forced update check against an overridden endpoint
 [void][BdServer]::Take();$null=Cmd $data 'update-check';Start-Sleep -Seconds 6;$api=@([BdServer]::Take()|Where-Object{$_ -like '/api*'}).Count
 Soft "${label}: update-check with RAIJIN_TEST_GITHUB_BASE $(if($expectEffects){'reaches the loopback endpoint'}else{'sends no request to the overridden endpoint'})" ($(if($expectEffects){$api -ge 1}else{$api -eq 0})) "api requests=$api"}
try{
 # A. normal build, no flag
 $dA=New-Data;$null=Launch $NormalExe $dA @() @{};$f=Join-Path $dA "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,"new-tab`nnavigate-active:$base/shouldnotload");Start-Sleep -Seconds 5;[void][BdServer]::Take()
 $consumed=-not(Test-Path $f);Check 'A (normal, no flag): a command file in the data folder is not consumed' (-not $consumed) "fileStillThere=$(-not $consumed)"
 Check 'A (normal, no flag): no test state files are written and the page was not loaded' (-not (Test-Path (Join-Path $dA native-state.txt)) -and -not (@([BdServer]::Take()|Where-Object{$_ -like '/shouldnotload*'}).Count)) "nativeState=$(Test-Path (Join-Path $dA native-state.txt))"
 Check 'A (normal, no flag): the process is still running normally' (-not $script:p.HasExited) 'running'
 Finish $dA
 # B. normal build, flag, endpoint override present
 $dB=New-Data;$null=Launch $NormalExe $dB @('--test-open-file') @{RAIJIN_TEST_GITHUB_BASE=$base};Exercise 'B (normal build, flag)' $NormalExe $dB $false;Finish $dB
 # C. fault build, flag, same override
 $dC=New-Data;$null=Launch $FaultExe $dC @('--test-open-file') @{RAIJIN_TEST_GITHUB_BASE=$base};Exercise 'C (fault build, flag)' $FaultExe $dC $true;Finish $dC
 # D. argument injection through the link handler's command line
 foreach($case in @(@('normal',$NormalExe,$false),@('fault',$FaultExe,$true))){
  $dD=New-Data;[void][BdServer]::Take();$sw=[Diagnostics.Stopwatch]::StartNew()
  $pd=Start-Process $case[1] -ArgumentList @('--open-url',"$base/injected",'--test-open-file','--data-dir',('"'+$dD+'"')) -PassThru
  $exited=$pd.WaitForExit(8000);$code=if($exited){$pd.ExitCode}else{$null};$win=$false;if(-not $exited){$h=Wait-Window $pd 6;$win=($h -ne [IntPtr]::Zero)}
  $hit=@(1..30|%{Start-Sleep -Milliseconds 200;[BdServer]::Take()}|Where-Object{$_ -like '/injected*'}).Count
  if(-not $case[2]){Soft "D (normal build): '--open-url <link>' followed by extra flags is refused (exit code 2, no window, no request)" ($exited -and $code -eq 2 -and -not $win -and $hit -eq 0) "exited=$exited code=$code window=$win requests=$hit"}
  else{Soft "D (fault build): owned test launches keep accepting extra flags (the link loads in the owned profile)" ((-not $exited) -and $hit -ge 1) "exited=$exited requests=$hit"}
  if($pd -and -not $pd.HasExited){$script:p=$pd;Finish $dD}}
}catch{$failure=$_.Exception.Message}finally{
 if($script:p -and -not $script:p.HasExited){try{Stop-Process -Id $script:p.Id -Force}catch{}};[BdServer]::Stop()
 @{schema=1;normalSha256=(Get-FileHash $NormalExe).Hash;faultSha256=(Get-FileHash $FaultExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profiles, loopback server. Normal and fault builds are different binaries; B/D(normal) qualify the normal build, C/D(fault) only the fault build.'}|ConvertTo-Json -Depth 5|Set-Content $Output}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -Wrap
