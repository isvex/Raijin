[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate,[switch]$NoWindowUi)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-security-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$tlsPort=Free-Port;$debug=Free-Port
$server=Start-Job -ArgumentList $tlsPort,$root -ScriptBlock {
 param($port,$root)
 # Fixture-only certificate, never trusted or installed in a certificate store.
 $key=[Security.Cryptography.RSA]::Create(2048)
 $req=[Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=localhost',$key,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1)
 $generated=$req.CreateSelfSigned([DateTimeOffset]::UtcNow.AddMinutes(-1),[DateTimeOffset]::UtcNow.AddHours(1))
 # Schannel rejects ephemeral RSA handles. DefaultKeySet gives this test-only
 # key a temporary platform container, deleted on certificate disposal; no store.
 $pfx=$generated.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pkcs12)
 # X509CertificateLoader exists only on .NET 9+; Windows PowerShell 5.1 (.NET Framework) loads the same PKCS#12 through the constructor.
 try{$cert=if('System.Security.Cryptography.X509Certificates.X509CertificateLoader' -as [type]){[Security.Cryptography.X509Certificates.X509CertificateLoader]::LoadPkcs12($pfx,$null,[Security.Cryptography.X509Certificates.X509KeyStorageFlags]::DefaultKeySet)}else{[Security.Cryptography.X509Certificates.X509Certificate2]::new([byte[]]$pfx,[string]$null,[Security.Cryptography.X509Certificates.X509KeyStorageFlags]::DefaultKeySet)}}
 finally{[Array]::Clear($pfx,0,$pfx.Length);$generated.Dispose()}
 $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$listener.Start()
 [IO.File]::WriteAllText((Join-Path $root ready.txt),'ready')
 try{while($true){
  if(!$listener.Pending()){Start-Sleep -Milliseconds 20;continue}
  $client=$listener.AcceptTcpClient();$client.ReceiveTimeout=1000;$ssl=$null
  try{
   $stream=$client.GetStream();$stream.ReadTimeout=3000;$stream.WriteTimeout=3000
   $ssl=[Net.Security.SslStream]::new($stream,$false)
   $ssl.AuthenticateAsServer($cert,$false,[Security.Authentication.SslProtocols]::Tls12,$false)
   $reader=[IO.StreamReader]::new($ssl);$line=$reader.ReadLine()
   if($line -match '^GET '){
    [IO.File]::AppendAllText((Join-Path $root accepted-request.txt),"request`n")
    $body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>UNTRUSTED FIXTURE</title>must not load')
    $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
    $ssl.Write($header,0,$header.Length);$ssl.Write($body,0,$body.Length)
   }
  }catch{[IO.File]::AppendAllText((Join-Path $root tls-errors.txt),($_.Exception.Message+"`n"))}finally{if($ssl){$ssl.Dispose()};$client.Dispose()}
 }}finally{$listener.Stop();$cert.Dispose();$key.Dispose()}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
try{
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $root ready.txt));$i++){Start-Sleep -Milliseconds 250}
 Check 'untrusted TLS fixture ready' (Test-Path (Join-Path $root ready.txt)) 'untrusted fixture certificate; temporary Schannel key container'
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"
 $mode=if($InPrivate){@('--inprivate')}else{@()}
 $p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode) -PassThru
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $target=$null
 for($i=0;$i -lt 40 -and !$target;$i++){Start-Sleep -Milliseconds 500;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'Native WebView2 target unavailable.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$id=0
 function Eval($js){$r=Cdp $socket ([ref]$id) Runtime.evaluate @{expression=$js;returnByValue=$true;userGesture=$true};if($r.error -or $r.result.exceptionDetails){throw 'Security fixture JavaScript failed.'};$r.result.result.value}
 for($i=0;$i -lt 40 -and (Eval 'document.title') -ne 'New tab';$i++){Start-Sleep -Milliseconds 250}
 Check 'native initial document ready' ((Eval 'document.title') -eq 'New tab') 'automatic startup navigation completed'
 # Disabling message delivery need not remove/throw from the JavaScript method.
 # Readback of the actual WebView2 settings is the authoritative check below.
 $messagingSurface=Eval "typeof globalThis.chrome?.webview?.postMessage"
 $events=Join-Path $root security-checks.txt
 $record=if(Test-Path $events){Get-Content $events -Raw}else{''}
 Check 'mandatory host-bridge settings read back disabled' ($record -match 'content-boundaries=True') 'both WebMessageEnabled and HostObjectsAllowed read back false before navigation'
 $certificateNavigation=Cdp $socket ([ref]$id) Page.navigate @{url="https://127.0.0.1:$tlsPort/invalid-certificate"}
 Start-Sleep -Seconds 3
 $record=if(Test-Path $events){Get-Content $events -Raw}else{''}
 Check 'host explicitly cancels invalid certificate' ($record -match 'certificate-cancel=True') 'real TLS event; no bypass flags'
 Check 'untrusted server receives no document request' (!(Test-Path (Join-Path $root accepted-request.txt))) 'TLS fixture not loaded'
 # Raijin's own warning page covers the tab instead of a silent cancel; it offers Go back and Details only, never a way through.
 function CertState{Send-NativeCommand $p $root 'cert-page:state';Start-Sleep -Milliseconds 300;$m=@{};foreach($kv in ((Get-Content (Join-Path $root native-cert-page-state.txt) -Raw).Trim() -split ';')){$k,$v=$kv -split '=',2;$m[$k]=$v};$m}
 $c=CertState
 Check 'the blocked tab shows Raijin''s warning page' ($c.blocked -eq 'true' -and $c.shown -eq 'true') "blocked=$($c.blocked) shown=$($c.shown)"
 Check 'the warning page names the blocked site and a reason' ($c.host -eq "127.0.0.1:$tlsPort" -and [int]$c.status -ne 0) "host=$($c.host) status=$($c.status)"
 Send-NativeCommand $p $root 'cert-page:details';Start-Sleep -Milliseconds 300;$c=CertState
 Check 'Details opens on the warning page' ($c.details -eq 'true') "details=$($c.details)"
 Send-NativeCommand $p $root 'cert-page:back';Start-Sleep -Milliseconds 500;$c=CertState
 Check 'Go back removes the warning page and keeps the previous page' ($c.blocked -eq 'false' -and $c.shown -eq 'false') "blocked=$($c.blocked) shown=$($c.shown) title=$(Eval 'document.title')"
 Check 'still no document request after the warning page' (!(Test-Path (Join-Path $root accepted-request.txt))) 'TLS fixture never loaded'
 [void](Cdp $socket ([ref]$id) Page.navigate @{url='about:blank'});Start-Sleep -Seconds 1
 # A picture or script with a bad certificate is refused by the engine but must not cover the page it sits on.
 [void](Eval "document.title='HOLDS IMAGE';var i=new Image();i.src='https://127.0.0.1:$tlsPort/pixel';document.body.appendChild(i);1");Start-Sleep -Seconds 3;$c=CertState
 Check 'a subresource with a bad certificate does not replace the page with the warning' ($c.blocked -eq 'false' -and $c.shown -eq 'false') "blocked=$($c.blocked) shown=$($c.shown)"
 # The event applies only to OS-registered schemes. This URI can only open the
 # read-only About page if cancellation regresses; no settings action or message.
 $settingsBefore=@(Get-Process SystemSettings -ErrorAction SilentlyContinue|Select-Object -ExpandProperty Id)
 [void](Cdp $socket ([ref]$id) Page.navigate @{url='ms-settings:about'})
 Start-Sleep -Seconds 2
 $record=Get-Content $events -Raw
 Check 'host explicitly cancels external scheme' ($record -match 'external-scheme-cancel=True') 'registered read-only Settings About URI'
 $settingsNew=@(Get-Process SystemSettings -ErrorAction SilentlyContinue|Where-Object {$_.Id -notin $settingsBefore})
 Check 'external Settings process not launched' ($settingsNew.Count -eq 0) 'process inventory before/after; existing processes left alone'
 Check 'all security cancellation calls succeeded' ($record -notmatch '=False') $record.Trim()
}finally{
 if($socket){$socket.Dispose()}
 if($p -and !$p.HasExited){if($NoWindowUi){Stop-NativeFixture $p $root}else{[void]$p.CloseMainWindow()};if(!$p.WaitForExit(10000)){foreach($child in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 Stop-Job $server;Remove-Job $server
 @{schema=1;noWindowUi=[bool]$NoWindowUi;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;messagingSurface=$messagingSurface;certificateNavigation=$certificateNavigation;tlsErrors=$(if(Test-Path (Join-Path $root tls-errors.txt)){Get-Content (Join-Path $root tls-errors.txt)}else{@()});checks=$checks.ToArray();scope='Owned disposable profile; mandatory COM setting readbacks; untrusted loopback TLS certificate never installed/trusted, temporary Schannel key container disposed; registered read-only ms-settings:about URI. JavaScript method presence is not message-delivery enablement. No permission/capture/HTTPS-first parity claim.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
