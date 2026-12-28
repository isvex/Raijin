[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate,[switch]$BackgroundOnly,[ValidateRange(0,60)][int]$ForegroundWaitSeconds=0)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
# The cookie switch (ADR 0072) makes Chromium's tracking protection and storage partitioning stall http loopback cross-site test frames, which hides what this suite checks (found by disabling them one by one; real https embeds are unaffected, see Measure-EmbedCompat). The ThirdPartyCookies suite covers the switch with the real defaults. Test-only browser argument, added to this suite's launch below.
$featureArgs='--disable-features=TrackingProtection3pcd,ThirdPartyStoragePartitioning'
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-permissions-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$debug=Free-Port
$server=Start-Job -ArgumentList $port,$root -ScriptBlock {
 param($port,$root)
 $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$listener.Start()
 [IO.File]::WriteAllText((Join-Path $root ready.txt),'ready')
 try{while($true){if(!$listener.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$listener.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=3000;$s.WriteTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};while($r.ReadLine()){}
   $body=@'
<!doctype html><meta charset=utf-8><title>Native permission fixture</title><h1>Owned permission fixture</h1><video id=video autoplay muted></video><script>
window.result='idle';window.stream=null;
window.notify=()=>{window.result='pending';Notification.requestPermission().then(r=>window.result=r)};
window.camera=()=>{window.result='pending';navigator.mediaDevices.getUserMedia({video:true}).then(s=>{window.stream=s;video.srcObject=s;window.result='allowed'}).catch(e=>window.result=e.name)};
window.microphone=()=>{window.result='pending';navigator.mediaDevices.getUserMedia({audio:true}).then(s=>{window.stream=s;window.result='allowed'}).catch(e=>window.result=e.name)};
window.locationRequest=()=>{window.result='pending';navigator.geolocation.getCurrentPosition(()=>window.result='allowed',()=>window.result='denied')};
window.addEventListener('message',e=>{if(e.data==='camera')camera();if(e.data?.fixtureResult)window.frameResult=e.data.fixtureResult});
if(window.parent!==window)setInterval(()=>parent.postMessage({fixtureResult:window.result},'*'),100);
</script>
'@
   $bytes=[Text.Encoding]::UTF8.GetBytes($body);$header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($bytes.Length)`r`nConnection: close`r`n`r`n")
   $s.Write($header,0,$header.Length);$s.Write($bytes,0,$bytes.Length)
  }catch{[IO.File]::AppendAllText((Join-Path $root fixture-errors.txt),($_.Exception.Message+"`n"))}finally{$c.Dispose()}
 }}finally{$listener.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$p=$null;$socket=$null;$failure=$null;$completed=$false
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Eval($js,[bool]$gesture=$true){$r=Cdp $socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true;userGesture=$gesture};if($r.error -or $r.result.exceptionDetails){throw 'Permission fixture JavaScript failed.'};$r.result.result.value}
function Wait-Value($js,$expected){for($i=0;$i -lt 60;$i++){if((Eval $js) -eq $expected){return $true};Start-Sleep -Milliseconds 100};$false}
function Command($text){$path=Join-Path $root native-commands.txt;[IO.File]::WriteAllText(($path+'.tmp'),$text);Move-Item -LiteralPath ($path+'.tmp') -Destination $path -Force;for($i=0;$i -lt 40 -and (Test-Path $path);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $path){throw 'Native fixture command not consumed.'}}
function State{ $path=Join-Path $root native-state.txt;if(Test-Path $path){Remove-Item -LiteralPath $path};Command 'state';for($i=0;$i -lt 30 -and !(Test-Path $path);$i++){Start-Sleep -Milliseconds 100};@(Get-Content $path|ForEach-Object {$v=@{};foreach($pair in ($_ -split ';')){$a=$pair -split '=',2;$v[$a[0]]=$a[1]};[pscustomobject]$v}) }
Add-Type -TypeDefinition 'using System;using System.Runtime.InteropServices;public static class Win32Mouse{[DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);[DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,IntPtr e);}'
function Review{
 # The review is a top-level dialog owned by the main window; recent Windows versions list owned windows under their owner in UI Automation, not under the desktop.
 $title="Raijin $([char]0x2014) Site permission"
 $byName=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$title)
 for($i=0;$i -lt 40;$i++){
  $windows=[Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty,$p.Id))
  $windows=@($windows)+@([Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Descendants,$byName))
  foreach($w in $windows){
   if($w.Current.Name -eq $title){return $w}
   $inner=$w.FindFirst([Windows.Automation.TreeScope]::Descendants,$byName);if($inner){return $inner}
  }
  Start-Sleep -Milliseconds 100
 };throw 'No native permission review window.'
}
# A read-only multiline Edit exposes ValuePattern on older Windows builds and TextPattern on current ones.
function Edit-Text($e){$o=$null;if($e.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$o)){return $o.Current.Value};if($e.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern,[ref]$o)){return $o.DocumentRange.GetText(-1)};$e.Current.Name}
function Press-Review($review,$button){
 $h=[IntPtr]$review.Current.NativeWindowHandle
 if([W.U]::GetForegroundWindow() -ne $h){throw 'Review is not foreground; nothing invoked.'}
 $control=ById $review ([string]$button);if(!$control){throw 'Native review control not found.'}
 # A real mouse click on the verified-foreground owned dialog, as a person would (UI Automation Invoke is not used: it does not exercise the dialog's own input path).
 $r=$control.Current.BoundingRectangle;$x=[int]($r.X+$r.Width/2);$y=[int]($r.Y+$r.Height/2)
 if([W.U]::GetForegroundWindow() -ne $h){throw 'Review lost the foreground; nothing clicked.'}
 [void][Win32Mouse]::SetCursorPos($x,$y);Start-Sleep -Milliseconds 80;[Win32Mouse]::mouse_event(2,0,0,0,[IntPtr]::Zero);[Win32Mouse]::mouse_event(4,0,0,0,[IntPtr]::Zero)
}
function Go($url){[void](Cdp $socket ([ref]$script:id) Page.navigate @{url=$url});if(!(Wait-Value 'document.title' 'Native permission fixture')){throw 'Owned page not ready.'};Start-Sleep -Milliseconds 500}
try{
 for($i=0;$i -lt 40 -and !(Test-Path (Join-Path $root ready.txt));$i++){Start-Sleep -Milliseconds 100}
 Check 'loopback permission fixture ready' (Test-Path (Join-Path $root ready.txt)) 'owned local HTTP, no trusted certificate'
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --use-fake-device-for-media-stream --mute-audio $featureArgs"
 $mode=if($InPrivate){@('--private')}else{@()}
 $launch=@{FilePath=$NativeExe;ArgumentList=(@('--data-dir',('"'+$root+'"'),'--test-open-file','--test-eager-home')+$mode);PassThru=$true}
 if($BackgroundOnly){$launch.WindowStyle='Hidden'}
 $p=Start-Process @launch
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs
 $h=[IntPtr]::Zero;if(!$BackgroundOnly){$h=Wait-Window $p;Place $h}
 $target=$null
 for($i=0;$i -lt 60 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page|Select-Object -First 1}catch{}}
 if(!$target){throw 'No owned native controller.'}
 $socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 Check 'initial protected document ready' (Wait-Value 'document.title' 'New tab') 'host startup navigation completes before fixture navigation'
 Go "http://127.0.0.1:$port/"
 if($BackgroundOnly){
  Check 'test host has no foreground eligibility' ([W.U]::GetForegroundWindow() -ne $h) 'hidden owned host; no window activation/input'
  foreach($request in @('camera()','microphone()')){
   [void](Eval $request $false)
   Check "background $request denied" (Wait-Value 'window.result' 'NotAllowedError') 'real permission event, fake devices only'
   Check "background $request has no review" ((State)[0].review -eq 'false') 'host foreground guard'
  }
  [void](Eval 'locationRequest()' $false)
  Check 'background geolocation denied' (Wait-Value 'window.result' 'denied') 'no location granted'
  $record=Get-Content (Join-Path $root security-checks.txt) -Raw
  Check 'real permission args disable profile persistence' ($record -match 'permission-not-persisted=True' -and $record -notmatch '=False') 'actual COM SavesInProfile readback'
  Check 'host explicitly records denied requests' ($record -match 'permission-denied=True' -and $record -notmatch 'permission-allowed=') 'not a Chromium-only denial'
  Add-Content -LiteralPath (Join-Path $root open.txt) "http://127.0.0.1:$port/second"
  for($i=0;$i -lt 30 -and @((State)).Count -lt 2;$i++){Start-Sleep -Milliseconds 100}
  Check 'fixture opens another controller' (@((State)).Count -eq 2) 'owned command channel'
  $state=State;Check 'ordinary quiet hidden tab remains eligible' ($state[0].eligible -eq 'true') $state[0]
  Command 'suspend:0';Start-Sleep -Milliseconds 500
  Check 'quiet hidden tab actually suspends' ((State)[0].sleeping -eq 'true') 'real WebView2 TrySuspend; only fixture idle age omitted'
  Command 'select:0';Check 'selecting suspended tab resumes it' ((State)[0].sleeping -eq 'false') 'real WebView2 Resume'
  Check 'resumed page remains responsive' ((Eval 'document.title') -eq 'Native permission fixture') 'DevTools only'
  $completed=$true;return
 }
 if($ForegroundWaitSeconds){Write-Host 'Waiting for the owned native window to become foreground.';$wait=[Diagnostics.Stopwatch]::StartNew();while([W.U]::GetForegroundWindow() -ne $h -and $wait.Elapsed.TotalSeconds -lt $ForegroundWaitSeconds){Start-Sleep -Milliseconds 200}}
 Use-Foreground $p $h
 Check 'owned native window foreground' ([W.U]::GetForegroundWindow() -eq $h) 'no focus guard bypass'
 # Third-party camera must not receive the top-level review, even with a delegated frame policy.
 [void](Eval "window.frameResult='idle';let f=document.createElement('iframe');f.id='cross';f.allow='camera *';f.src='http://localhost:$port/frame';document.body.appendChild(f)")
 Start-Sleep -Seconds 1;[void](Eval "document.querySelector('#cross').contentWindow.postMessage('camera','*')")
 $frameOk=Wait-Value 'window.frameResult' 'NotAllowedError';Check 'third-party camera denied' $frameOk ("different loopback hostname; fake camera only; frameResult=$(Eval 'window.frameResult') frames=$(Eval 'document.querySelectorAll(''iframe'').length')")
 Check 'third-party denial creates no review' ((State)[0].review -eq 'false') 'same-origin default guard'
 # Review cancellation on a tab switch; no allowance may leak into a later page.
 [void](Eval 'microphone()');$review=Review
 Check 'native permission dialog labels exact origin' ((Edit-Text (ById $review '100')) -like "*http://127.0.0.1:$port*") 'native readonly text, temporary decision'
 Check 'review defaults keyboard focus to Deny' ([Windows.Automation.AutomationElement]::FocusedElement.Current.AutomationId -eq '2') 'Deny is first/default button'
 Add-Content -LiteralPath (Join-Path $root open.txt) "http://127.0.0.1:$port/second"
 Check 'tab switch cancels pending microphone review' (Wait-Value 'window.result' 'NotAllowedError') 'deferral completed with Deny'
 Command 'select:0';Use-Foreground $p $h
 # Navigation while a geolocation review is open cancels the old deferral.
 [void](Eval 'locationRequest()');$review=Review
 Go "http://127.0.0.1:$port/replacement"
 Check 'navigation removes pending review' ((State)[0].review -eq 'false') 'navigation epoch changes'
 Use-Foreground $p $h
 [void](Eval 'camera()');$review=Review;Press-Review $review 1
 $camOk=Wait-Value 'window.result' 'allowed';Check 'foreground reviewed fake camera plays' $camOk ("fake Chromium device, no real camera and no fake-UI bypass; result=$(Eval 'window.result')")
 Check 'camera grant latches capture veto' ((State)[0].capture -eq 'true') 'conservative lifecycle state'
 [void](Eval 'window.stream.getTracks().forEach(t=>t.stop())')
 Check 'stopping tracks retains conservative veto' ((State)[0].capture -eq 'true') 'no unreliable page polling'
 Command 'select:1'
 $state=State;Check 'hidden capture tab is ineligible for suspension' ($state[0].eligible -eq 'false') $state[0]
 Command 'suspend:0';Check 'explicit fixture sleep attempt preserves capture tab' ((State)[0].sleeping -eq 'false') 'same host vetoes; only idle-age threshold omitted by fixture command'
 Go "http://127.0.0.1:$port/new-document"
 $state=State;Check 'replacement content clears capture latch' ($state[0].capture -eq 'false') 'actual ContentLoading event'
 Check 'ordinary hidden quiet tab is eligible' ($state[0].eligible -eq 'true') $state[0]
 Command 'suspend:0';Start-Sleep -Milliseconds 500
 Check 'eligible hidden tab really suspends' ((State)[0].sleeping -eq 'true') 'actual WebView2 TrySuspend completion'
 Command 'select:0';Check 'selecting suspended tab resumes it' ((State)[0].sleeping -eq 'false') 'actual Resume'
 Check 'resumed document remains responsive' ((Eval 'document.title') -eq 'Native permission fixture') 'DevTools evaluation after resume'
 [void](Eval 'notify()');$review=Review;Press-Review $review 1
 $noteOk=Wait-Value 'window.result' 'granted';Check 'foreground reviewed notifications are allowed' $noteOk "result=$(Eval 'window.result')"
 Command 'select:1'
 $state=State;Check 'a hidden tab allowed to notify is ineligible for suspension' ($state[0].eligible -eq 'false') $state[0]
 Command 'suspend:0';Check 'explicit sleep attempt keeps the notifying tab awake' ((State)[0].sleeping -eq 'false') 'its notifications keep working'
 Command 'select:0'
 $record=Get-Content (Join-Path $root security-checks.txt) -Raw
 Check 'permission decisions are not profile-persistent' ($record -match 'permission-not-persisted=True' -and $record -notmatch 'permission-not-persisted=False') 'actual SavesInProfile readbacks'
 Check 'host recorded foreground Allow' ($record -match 'permission-allowed=True') 'actual permission args State write'
 Check 'no security setter failure' ($record -notmatch '=False') 'mandatory setter results'
 $completed=$true
}catch{$failure=$_.Exception.Message;throw}finally{
 if($socket){$socket.Dispose()};if($p -and !$p.HasExited){if(!$BackgroundOnly){[void]$p.CloseMainWindow();[void]$p.WaitForExit(10000)};if(!$p.HasExited){foreach($child in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs;Stop-Job $server;Remove-Job $server
 @{schema=1;completed=$completed;error=$failure;inPrivate=[bool]$InPrivate;backgroundOnly=[bool]$BackgroundOnly;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();scope='Owned loopback pages/profiles, fake Chromium devices without fake permission UI. BackgroundOnly performs no Windows UI inputs/activation, grants no permissions and force-closes only its owned process tree. UI route invokes controls only in verified foreground review; incomplete reports never prove that route. No actual camera/microphone/location or screen source granted. Fixture sleep command omits idle age only, retains every host veto. No physical capture/picker/device or full replacement parity claim.'}|ConvertTo-Json -Depth 7|Set-Content $Output
}
