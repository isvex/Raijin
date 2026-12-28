[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Third-party cookie blocking (ADR 0072), on the exe's own built-in arguments (no extra switches passed in). Owned loopback origins: A = 127.0.0.1 (a page), B = 127.0.0.2 (a "tracker" / identity site).
# B is visited directly first and sets cookie `tp` (SameSite=None; Secure). Asserted: when A embeds B in a frame, B's frame request carries NO cookie, document.cookie in the frame is empty and the
# Storage Access API says no access (the tracker cannot recognise the visitor across sites); B as a first party still has its cookie (control), a session cookie B sets when visited directly is kept
# (sign-in flows), and a same-site frame (A in A) still carries A's own cookie. Owned disposable profile; no external traffic.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$port=Free-Port;$log=Join-Path $env:TEMP ("tpc-"+[guid]::NewGuid().ToString('N')+".log");$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-tpc-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
$srvA=[Net.HttpListener]::new();$srvA.Prefixes.Add("http://127.0.0.1:$port/");$srvA.Start();$srvB=[Net.HttpListener]::new();$srvB.Prefixes.Add("http://127.0.0.2:$port/");$srvB.Start()
$body={param($l,$log,$port)while($l.IsListening){try{$x=$l.GetContext();$path=$x.Request.Url.AbsolutePath;$cookie=$x.Request.Headers['Cookie'];if(!$cookie){$cookie='none'};Add-Content -Path $log -Value ("{0}|{1}|{2}" -f $x.Request.Url.Host,$path,$cookie)
  $html='<title>x</title>'
  if($x.Request.Url.Host -eq '127.0.0.2'){
   if($path -eq '/set'){$x.Response.AddHeader('Set-Cookie','tp=tracker123; Path=/; SameSite=None; Secure; Max-Age=600');$html='<title>B-SET</title>set'}
   elseif($path -eq '/frame'){$html="<title>f</title><script>(async()=>{let sa='n/a';try{sa=String(await document.hasStorageAccess())}catch(e){sa='err'};parent.postMessage('doc['+document.cookie+']sa['+sa+']','*')})()</script>"}
   elseif($path -eq '/login'){$x.Response.AddHeader('Set-Cookie','sess=login456; Path=/; SameSite=None; Secure; Max-Age=600');$html='<title>B-LOGIN</title>login done'}
   elseif($path -eq '/after'){$html="<title>AFTER:$cookie</title>after"}
  } else {
   if($path -eq '/seta'){$x.Response.AddHeader('Set-Cookie','own=alpha; Path=/; SameSite=Lax; Max-Age=600');$html='<title>A-SET</title>set'}
   elseif($path -eq '/embed'){$html="<title>waiting</title><script>onmessage=e=>{document.title=e.data};</script><iframe src='http://127.0.0.2:$port/frame'></iframe>"}
   elseif($path -eq '/embed-own'){$html="<title>own-embed</title><iframe src='http://127.0.0.1:$port/own-frame'></iframe>"}
   elseif($path -eq '/own-frame'){$html='<title>own</title>own'}
  }
  $b=[Text.Encoding]::UTF8.GetBytes($html);$x.Response.ContentType='text/html; charset=utf-8';$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}
$psA=[PowerShell]::Create();[void]$psA.AddScript($body).AddArgument($srvA).AddArgument($log).AddArgument($port);[void]$psA.BeginInvoke()
$psB=[PowerShell]::Create();[void]$psB.AddScript($body).AddArgument($srvB).AddArgument($log).AddArgument($port);[void]$psB.BeginInvoke()
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Titles{Cmd 'state';(Get-Content (Join-Path $data native-tools-state.txt))[0]}
function ReadLog{for($i=0;$i -lt 20;$i++){try{$fs=[IO.File]::Open($log,'Open','Read','ReadWrite');try{$r=New-Object IO.StreamReader $fs;return $r.ReadToEnd() -split "`r?`n"}finally{$fs.Dispose()}}catch{Start-Sleep -Milliseconds 100}};@()}
function Go($url,$title,[int]$sec=20){Cmd "navigate-active:$url";for($i=0;$i -lt $sec*4;$i++){if((Titles) -match $title){return};Start-Sleep -Milliseconds 250}}
function Last($pattern){$l=@(ReadLog|?{$_ -like $pattern})|Select-Object -Last 1;if($l){($l -split '\|',3)[2]}else{'no-request'}}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 Go "http://127.0.0.2:$port/set" "B-SET";Go "http://127.0.0.2:$port/after" "AFTER"
 Check 'first-party control: the tracker site still has its own cookie when visited directly' ((Titles) -match 'AFTER:tp=tracker123') (Titles)
 Go "http://127.0.0.1:$port/seta" "A-SET"
 Cmd "navigate-active:http://127.0.0.1:$port/embed";$waited=0;for($i=0;$i -lt 60 -and (Last '127.0.0.2|/frame|*') -eq 'no-request';$i++){Start-Sleep -Milliseconds 500};$waited=$i*0.5;Start-Sleep 2
 $frame=Last '127.0.0.2|/frame|*';$t=Titles;for($i=0;$i -lt 40 -and $t -notmatch 'doc\[';$i++){Start-Sleep -Milliseconds 250;$t=Titles}
 Check 'a third-party frame request carries no cookie of its own site' ($frame -eq 'none') "cookie header: $frame; server saw: $((ReadLog) -join ' / ')"
 Check 'inside another site the frame cannot read its cookie or get storage access' ($t -match 'doc\[\]sa\[false\]') $t
 Cmd "navigate-active:http://127.0.0.1:$port/embed-own";Start-Sleep 4;$own=Last '127.0.0.1|/own-frame|*'
 Check 'a same-site frame still carries the site''s own cookie' ($own -match 'own=alpha') "cookie header: $own"
 Go "http://127.0.0.2:$port/login" "B-LOGIN";Go "http://127.0.0.2:$port/after" "AFTER"
 Check 'a session cookie set by a site visited directly (sign-in) is kept' ((Titles) -match 'AFTER:.*sess=login456') (Titles)
 # Saved logins must outlive a full restart of the browser with the switch on: close it, start it again on the same profile, and visit the sign-in site and the first-party site directly.
 Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 Go "http://127.0.0.2:$port/after" "AFTER"
 Check 'after a full restart the saved sign-in cookie is still sent to its site' ((Titles) -match 'AFTER:.*sess=login456') (Titles)
 Go "http://127.0.0.1:$port/embed-own" "own-embed";Start-Sleep 3
 Check 'after a full restart a site''s own cookie is still sent' ((Last '127.0.0.1|/own-frame|*') -match 'own=alpha') (Last '127.0.0.1|/own-frame|*')
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $srvA.Stop();$srvB.Stop();$psA.Dispose();$psB.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback origins only.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
