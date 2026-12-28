[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Website dark mode and SVG logos: a page with a dark SVG wordmark on a transparent background must show the wordmark LIGHT on the darkened page (Chromium skips large SVG images in website dark mode
# unless the AutoDarkModeSVGSizeThreshold feature is off, which Raijin's constant browser argument does). Painted pixels are read from a screenshot because the renderer darkens at paint time.
# Owned disposable profile, loopback fixture, owned test channel only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -AssemblyName System.Drawing
if(Test-Path $Output){throw 'Use fresh output.'}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$web=Free-Port;$debug=Free-Port
$logo="<svg xmlns='http://www.w3.org/2000/svg' width='260' height='60'><text x='4' y='44' font-family='Arial' font-size='40' font-weight='bold' fill='#111'>WORDMARK</text></svg>"
$page='<!doctype html><meta charset=utf-8><title>logo</title><body style="margin:0;background:#fff;font:16px Arial"><div style="padding:20px"><img id=logo src="/logo.svg" width=260 height=60></div><p style="padding:0 20px">Body text on a white page.</p></body>'
$srv=[Net.HttpListener]::new();$srv.Prefixes.Add("http://127.0.0.1:$web/");$srv.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($s,$h,$l)while($s.IsListening){try{$x=$s.GetContext();if($x.Request.Url.AbsolutePath -eq '/logo.svg'){$b=[Text.Encoding]::UTF8.GetBytes($l);$x.Response.ContentType='image/svg+xml'}else{$b=[Text.Encoding]::UTF8.GetBytes($h);$x.Response.ContentType='text/html; charset=utf-8'};$x.Response.AddHeader('Cache-Control','no-store');$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($srv).AddArgument($page).AddArgument($logo);[void]$ps.BeginInvoke()
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/darksvg-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($root)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$sock=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($v){$f=Join-Path $root "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Shot($name){$r=Cdp $sock ([ref]$id) Page.captureScreenshot @{format='png'};$f=Join-Path $root "$name.png";[IO.File]::WriteAllBytes($f,[Convert]::FromBase64String($r.result.data));$f}
function Region($file,$x0,$y0,$x1,$y1){$b=[Drawing.Bitmap]::new($file);try{$max=0.0;$sum=0.0;$n=0;for($y=$y0;$y -lt $y1;$y++){for($x=$x0;$x -lt $x1;$x++){$c=$b.GetPixel($x,$y);$l=0.2126*$c.R+0.7152*$c.G+0.0722*$c.B;$sum+=$l;$n++;if($l -gt $max){$max=$l}}};[pscustomobject]@{mean=[math]::Round($sum/$n,1);max=[math]::Round($max,1)}}finally{$b.Dispose()}}
try{
 $old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $t=$null;for($i=0;$i -lt 80 -and !$t;$i++){Start-Sleep -Milliseconds 250;try{$t=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$t){throw 'No page target'};$sock=[Net.WebSockets.ClientWebSocket]::new();[void]$sock.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 [void](Cdp $sock ([ref]$id) Page.enable)
 Cmd 'dark-system:dark';Start-Sleep -Seconds 3;Cmd "navigate-active:http://127.0.0.1:$web/?dark";Start-Sleep -Seconds 4
 $dark=Shot 'dark';$bg=Region $dark 600 300 700 340;$w=Region $dark 24 24 280 80
 Check 'the darkened page background is dark' ($bg.mean -lt 60) "background mean=$($bg.mean)"
 Check 'the dark SVG wordmark is light on the darkened page' ($w.max -gt 150) "wordmark region max=$($w.max) (a skipped SVG stays near the background, below 60)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($sock){$sock.Dispose()}
 if($p -and !$p.HasExited){Stop-NativeFixture $p $root;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $srv.Stop();$ps.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile, loopback fixture, painted pixels.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
