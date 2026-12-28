[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$SetupOnly)
# The ext-add fixture command is available in fault-injection builds.
# Native extensions (0.9.50+): an owned unpacked MV3 fixture whose content script prefixes page titles on a loopback
# page, so the suite sees the engine actually run it. Install (review skipped by the fixture channel), run, options page
# as a tab, turn off, restart persistence, remove; refusals for an invalid manifest and a folder inside Raijin's data;
# private windows have none. Owned windows/data only; no network beyond loopback.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeExtWin' -as [type])){Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class NativeExtWin {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p,IntPtr after,string c,string t);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr h,int n);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr h,uint f);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h,uint m,IntPtr w,StringBuilder b);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")] static extern IntPtr SendString(IntPtr h,uint m,IntPtr w,string s);
 public static void SetText(IntPtr h,string text){SendString(h,0xC,IntPtr.Zero,text);}
 public static string Text(IntPtr h){var b=new StringBuilder(1024);SendText(h,13,(IntPtr)b.Capacity,b);return b.ToString();}

 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint command);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
Add-Type -AssemblyName System.Drawing
function Capture($h,$name){$r=[NativeExtWin+R]::new();[void][NativeExtWin]::GetWindowRect($h,[ref]$r);$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][NativeExtWin]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save([IO.Path]::ChangeExtension($Output,$name+'.png'))}finally{$g.Dispose();$b.Dispose()}}
function Check-PageHidden($h){if([NativeExtWin]::IsWindowVisible($h)){throw 'Extensions page overlaps another tab.'}}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Ext($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-extensions-state.txt));@{status=($l[0] -replace '^status=','');exts=@($l|?{$_ -match '^ext=' -and $_ -match ';bundled=false;'}|%{Parse $_});index=(($l|?{$_ -match '^index='}) -replace 'index=','');urls=(($l|?{$_ -match '^urls='}) -replace 'urls=','')}}
function UserIndex($o,$name='Raijin Test Ext'){Cmd $o state;$rows=@(Get-Content (Join-Path $o.data native-extensions-state.txt)|Where-Object {$_ -match '^ext='});for($i=0;$i -lt $rows.Count;$i++){if($rows[$i] -match ';bundled=false;' -and $rows[$i].EndsWith(";name=$name")){return $i}};throw 'Owned fixture extension is absent.'}
function Titles($o){Cmd $o 'state';(Parse (Get-Content (Join-Path $o.data native-tools-state.txt))[0]).titles}
function Wait-Ext($o,$cond){for($i=0;$i -lt 40;$i++){$e=Ext $o;if(& $cond $e){return $e};Start-Sleep -Milliseconds 250};Ext $o}
function Toolbar-Entries($o){Cmd $o 'ext-toolbar-state';Get-Content (Join-Path $o.data native-extension-toolbar-state.txt)}
function Owned-ToolbarMenu($o){
 $h=[IntPtr]::Zero
 while(($h=[NativeExtWin]::FindWindowExW([IntPtr]::Zero,$h,'#32768',$null)) -ne 0){
  [uint32]$owner=0
  [void][NativeExtWin]::GetWindowThreadProcessId($h,[ref]$owner)
  if($owner -eq $o.p.Id -and [NativeExtWin]::IsWindowVisible($h)){return $h}
 }
}
function Compatibility-Details($o,$page){
 $button=[NativeExtWin]::GetDlgItem($page,972)
 if(![NativeExtWin]::IsWindowVisible($button) -or ![NativeExtWin]::IsWindowEnabled($button)){throw 'Compatibility button is unavailable.'}
 [void][NativeExtWin]::PostMessageW($button,0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 function Find-OwnedDetails {
  $handle=[IntPtr]::Zero
  while(($handle=[NativeExtWin]::FindWindowExW([IntPtr]::Zero,$handle,'#32770','Compatibility details')) -ne 0){
   [uint32]$owner=0
   [void][NativeExtWin]::GetWindowThreadProcessId($handle,[ref]$owner)
   if($owner -eq $o.p.Id){return $handle}
  }
 }
 Wait-Setup {Find-OwnedDetails} 'owned compatibility dialog'
 $handle=Find-OwnedDetails
 try {
  $control=[IntPtr]::Zero
  while(($control=[NativeExtWin]::FindWindowExW($handle,$control,'Static',[NullString]::Value)) -ne 0){
   [NativeExtWin]::Text($control)
  }
  $control=[IntPtr]::Zero # the flyout form puts the message in a read-only text box (owner, 2026-12-05: confirmations as flyouts)
  while(($control=[NativeExtWin]::FindWindowExW($handle,$control,'Edit',[NullString]::Value)) -ne 0){
   [NativeExtWin]::Text($control)
  }
 } finally {[void][NativeExtWin]::SendMessageW($handle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}
}
function Wait-Setup($cond,$name){for($i=0;$i -lt 100;$i++){if(& $cond){return};Start-Sleep -Milliseconds 125};throw "Timed out: $name"}
function Setup-Pages{@((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|Where-Object type -eq page)}
function Setup-Connect($target){
 $socket=[Net.WebSockets.ClientWebSocket]::new()
 [void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 $socket
}
function Setup-Eval($socket,$js,[bool]$gesture=$false){
 $r=Cdp $socket ([ref]$script:setupSeq) Runtime.evaluate @{expression=$js;returnByValue=$true;userGesture=$gesture}
 if($r.error -or $r.result.exceptionDetails){throw "Extension fixture script failed: $js"}
 $r.result.result.value
}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-ext-'+[guid]::NewGuid().ToString('N'));$ext=Join-Path $work 'fixture-ext';$bad=Join-Path $work 'bad-ext';[void][IO.Directory]::CreateDirectory($ext);[void][IO.Directory]::CreateDirectory($bad)
[IO.File]::WriteAllText((Join-Path $ext 'manifest.json'),'{"manifest_version":3,"name":"Raijin Test Ext","version":"1.0","permissions":["activeTab"],"content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["content.js"],"run_at":"document_end"}],"options_ui":{"page":"options.html","open_in_tab":true},"action":{"default_popup":"popup.html"}}')
 # A key keeps identity stable across fixture roots; an unkeyed unpacked ID depends on its absolute path.
 . (Join-Path $PSScriptRoot NativeTestCrypto.ps1);$testKey=[RaijinTestCrypto]::NewKey('rsa2048')
 try{$manifest=Get-Content (Join-Path $ext manifest.json) -Raw|ConvertFrom-Json;$manifest|Add-Member NoteProperty key ([Convert]::ToBase64String([RaijinTestCrypto]::Spki($testKey)));[IO.File]::WriteAllText((Join-Path $ext manifest.json),($manifest|ConvertTo-Json -Depth 8))}finally{([IDisposable]$testKey).Dispose()}
[IO.File]::WriteAllText((Join-Path $ext 'content.js'),"document.title='EXT '+document.title;")
[IO.File]::WriteAllText((Join-Path $ext 'options.html'),'<!doctype html><title>Ext Options</title><p>options')
[IO.File]::WriteAllText((Join-Path $ext 'popup.html'),'<!doctype html><title>Ext Popup</title><p>popup')
[IO.File]::WriteAllText((Join-Path $bad 'manifest.json'),'{"manifest_version":4,"name":"Bad","version":"1"}')
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$null=$r.ReadLine();while($r.ReadLine()){};$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Page</title><p>page");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
function Start-Owned($data,[switch]$Private,[switch]$Lazy,[int]$DebugPort){
 [void][IO.Directory]::CreateDirectory($data);$a=@('--data-dir',('"'+$data+'"'),'--test-open-file');if(!$Lazy){$a+='--test-eager-home'};if($Private){$a+='--private'}
 $old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
 try{
  if($DebugPort){$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$DebugPort --no-proxy-server"}
  $p=Start-Process $NativeExe -ArgumentList $a -PassThru
 }finally{$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old}
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}};Start-Sleep 2;$o
}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
try{
 $page="http://127.0.0.1:$port/page"
 # 0.9.58: an add requested while the engine is still starting waits for it instead of being refused.
 $early=Join-Path $work 'early';[void][IO.Directory]::CreateDirectory($early);$ep=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$early+'"'),'--test-open-file','--test-eager-home') -PassThru;$eo=@{p=$ep;data=$early};$running.Add($eo)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 100;try{Cmd $eo "ext-add:$ext" 1;break}catch{}};$first=(Ext $eo).status;$e=Wait-Ext $eo {param($x) $x.exts.Count -ge 1}
 Check 'an add requested while the engine starts is queued, not refused' ($e.exts.Count -eq 1 -and $first -notlike '*only in a normal*' -and $e.status -like 'Added Raijin Test Ext*') "first=$first status=$($e.status)"
 Stop-Owned $eo
 $data=Join-Path $work 'data';$debug=Free-Port;$o=Start-Owned $data -DebugPort $debug
 Cmd $o "ext-add:$bad";$e=Ext $o
 Check 'an invalid manifest is refused' ($e.status -eq 'This folder does not contain a valid Chrome extension manifest.' -and $e.exts.Count -eq 0) $e.status
 $inside=Join-Path $data 'inside-ext';Copy-Item $ext $inside -Recurse;Cmd $o "ext-add:$inside";$e=Ext $o
 Check 'a folder inside Raijin''s data is refused' ($e.status -like '*outside Raijin''s data folder*') $e.status
 Cmd $o "ext-add:$ext";$e=Wait-Ext $o {param($x) $x.exts.Count -ge 1}
 $copies=@(Get-ChildItem (Join-Path $data Extensions) -Directory -Filter 'user-*'|?{Test-Path (Join-Path $_.FullName manifest.json)})
 Check 'an unpacked extension installs from Raijin''s own copy' ($e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'true' -and $e.exts[0].name -eq 'Raijin Test Ext' -and $e.index -eq '1' -and $copies.Count -eq 1 -and $e.status -like 'Added Raijin Test Ext*') "status=$($e.status) copies=$($copies.Count)"
 Cmd $o "navigate-active:$page";Start-Sleep 3;$t=Titles $o
 Check 'the engine runs the extension on matching pages' ($t -eq 'EXT Page') $t
 $fixtureId=$e.exts[0].ext
 $o.p.Refresh();$toolbarOwner=$o.p.MainWindowHandle
 try {
  Cmd $o 'ext-toolbar-open'
  Wait-Setup {Owned-ToolbarMenu $o} 'owned Extensions toolbar menu'
  Check 'the Extensions toolbar opens a native menu' $true 'owned Windows menu window'
 } finally {[void][NativeExtWin]::SendMessageW($toolbarOwner,0x1F,[IntPtr]::Zero,[IntPtr]::Zero)}
 Check 'the toolbar prefers a declared popup over options' ((Toolbar-Entries $o) -contains "$fixtureId;chrome-extension://$fixtureId/popup.html") 'popup URL'
 Cmd $o "ext-toolbar:$fixtureId"
 Wait-Setup {Setup-Pages | Where-Object url -eq "chrome-extension://$fixtureId/popup.html"} 'toolbar popup navigation'
 $popupHandle=[NativeExtWin]::FindWindowW('RaijinExtensionToolbarPopup','Extension - Raijin')
 Check 'toolbar popup uses an owned compact window without adding a tab' ($popupHandle -ne 0 -and [NativeExtWin]::GetWindow($popupHandle,4) -eq $toolbarOwner -and (Ext $o).urls -eq $page) 'owned popup HWND'
 $script:setupSeq=0
 $toolbarSocket=Setup-Connect (Setup-Pages | Where-Object url -eq "chrome-extension://$fixtureId/popup.html")
 $toolbarChild=$null
 try {
  [void](Setup-Eval $toolbarSocket "addEventListener('message',e=>window.toolbarResult=e.data);window.open('$page/toolbar-setup','_blank');true" $true)
  Wait-Setup {Setup-Pages | Where-Object url -eq "$page/toolbar-setup"} 'setup from toolbar popup'
  $toolbarChild=Setup-Connect (Setup-Pages | Where-Object url -eq "$page/toolbar-setup")
  [void](Setup-Eval $toolbarChild "window.opener.postMessage('toolbar-ok','*');true")
  Wait-Setup {(Setup-Eval $toolbarSocket 'window.toolbarResult') -eq 'toolbar-ok'} 'toolbar opener callback'
  [void](Setup-Eval $toolbarChild "setTimeout(()=>window.close(),100);true")
  Wait-Setup {!(Setup-Pages | Where-Object url -eq "$page/toolbar-setup")} 'toolbar setup child closes'
  Check 'toolbar popup survives setup callback and child close' ([NativeExtWin]::IsWindow($popupHandle) -and (Setup-Eval $toolbarSocket 'document.title') -eq 'Ext Popup') 'live toolbar opener'
  [void](Setup-Eval $toolbarSocket "setTimeout(()=>window.close(),100);true")
  Wait-Setup {![NativeExtWin]::IsWindow($popupHandle)} 'toolbar popup closes'
  Check 'closing the toolbar popup leaves the browser tab running' (!$o.p.HasExited -and (Ext $o).urls -eq $page) 'browser remains open'
 } finally {
  if($toolbarChild){$toolbarChild.Dispose()}
  $toolbarSocket.Dispose()
 }
 $options=Join-Path $work 'options-only';[void][IO.Directory]::CreateDirectory($options)
 [IO.File]::WriteAllText((Join-Path $options manifest.json),'{"manifest_version":3,"name":"Options Only Fixture","version":"1.0","options_ui":{"page":"options.html?source=toolbar#settings","open_in_tab":true}}')
 [IO.File]::WriteAllText((Join-Path $options options.html),'<!doctype html><title>Toolbar Options</title>')
 Cmd $o "ext-add:$options"
 $optionsState=Wait-Ext $o {param($x) $x.exts.name -contains 'Options Only Fixture'}
 $optionsId=($optionsState.exts | Where-Object name -eq 'Options Only Fixture').ext
 Check 'an options-only extension appears with its complete settings URL' ($optionsId -and (Toolbar-Entries $o) -contains "$optionsId;chrome-extension://$optionsId/options.html?source=toolbar#settings") 'query and fragment preserved'
 Cmd $o "ext-toolbar:$optionsId"
 Wait-Setup {(Ext $o).urls -like "*chrome-extension://$optionsId/options.html?source=toolbar#settings"} 'toolbar options navigation'
 Check 'the toolbar opens the options-only settings page' ((Titles $o) -like '*Toolbar Options*') 'managed options tab'
 Cmd $o 'close:1'
 Cmd $o ("ext-remove:"+(UserIndex $o 'Options Only Fixture'))
 $null=Wait-Ext $o {param($x) $x.exts.Count -eq 1}
 Cmd $o ("ext-open:"+(UserIndex $o)+":options");Start-Sleep 3;$t=Titles $o;$e=Ext $o
 Check 'the options page opens as a tab' ($e.urls -like "*chrome-extension://$($e.exts[0].ext)/options.html*" -and $t -like '*Ext Options*') "urls=$($e.urls) titles=$t"
 $base="http://127.0.0.1:$port"
 $script:setupSeq=0;$opener=$null;$child=$null
 try {
  $opener=Setup-Connect (Setup-Pages | Where-Object url -like 'chrome-extension://*/options.html')
  [void](Setup-Eval $opener "addEventListener('message',e=>{if(e.origin==='$base')window.fixtureResult=e.data});true")
  $securityLog=Join-Path $o.data security-checks.txt
  $setupCount=@(Select-String -LiteralPath $securityLog -SimpleMatch 'setup-window-created=true').Count
  Wait-Setup {!(Setup-Eval $opener 'navigator.userActivation.isActive')} 'no preceding user activation'
  [void](Setup-Eval $opener "setTimeout(()=>window.open('$base/automatic','_blank'),50);true")
  Start-Sleep -Milliseconds 500
  Check 'automatic extension requests create no setup window' (!(Setup-Pages|Where-Object url -eq "$base/automatic") -and @(Select-String -LiteralPath $securityLog -SimpleMatch 'setup-window-created=true').Count -eq $setupCount) 'no owned child allocated'
  [void](Setup-Eval $opener "window.open('data:text/html,unsafe','_blank');true" $true)
  Start-Sleep -Milliseconds 300
  Check 'an extension gesture cannot open a disallowed setup scheme' (@(Select-String -LiteralPath $securityLog -SimpleMatch 'setup-window-created=true').Count -eq $setupCount) 'no owned child allocated'
  [void](Setup-Eval $opener "window.open('$base/direct','_blank');true" $true)
  Wait-Setup {Setup-Pages | Where-Object url -eq "$base/direct"} 'owned setup navigation'
  $handle=[NativeExtWin]::FindWindowW('RaijinExtensionSetup','Extension setup - Raijin')
  $owner=[NativeExtWin]::GetWindow($handle,4)
  [uint32]$childPid=0;[uint32]$ownerPid=0
  [void][NativeExtWin]::GetWindowThreadProcessId($handle,[ref]$childPid)
  [void][NativeExtWin]::GetWindowThreadProcessId($owner,[ref]$ownerPid)
  Check 'setup uses a separate top-level window owned by the browser' ($handle -ne 0 -and $owner -ne 0 -and $handle -ne $owner -and $childPid -eq $o.p.Id -and $ownerPid -eq $o.p.Id) 'owned HWND'
  $child=Setup-Connect (Setup-Pages | Where-Object url -eq "$base/direct")
  Check 'extension setup retains window.opener' (Setup-Eval $child 'window.opener !== null') 'live opener'
  [void](Setup-Eval $child "window.opener.postMessage('callback-ok','*');true")
  Wait-Setup {(Setup-Eval $opener 'window.fixtureResult') -eq 'callback-ok'} 'live opener callback'
  Check 'the setup callback reaches the originating extension' $true 'postMessage delivered'
  [void](Setup-Eval $child "setTimeout(()=>window.close(),100);true")
  Wait-Setup {![NativeExtWin]::IsWindow($handle) -and !(Setup-Pages | Where-Object url -eq "$base/direct")} 'script close'
  Check 'script close removes only the child and the opener stays alive' (!$o.p.HasExited -and (Setup-Eval $opener 'document.title') -eq 'Ext Options') 'browser and options page survive'
  $child.Dispose();$child=$null
  [void](Setup-Eval $opener "const setup=window.open('about:blank','_blank');if(setup)setup.location='$base/blank-redirect';true" $true)
  Wait-Setup {Setup-Pages | Where-Object url -eq "$base/blank-redirect"} 'blank popup redirect'
  $child=Setup-Connect (Setup-Pages | Where-Object url -eq "$base/blank-redirect")
  Check 'blank setup windows can navigate while retaining the opener' (Setup-Eval $child 'window.opener !== null') 'live opener after redirect'
  Cmd $o "navigate-active:$base/opener-replaced"
  Wait-Setup {!(Setup-Pages | Where-Object url -eq "$base/blank-redirect")} 'opener navigation closes setup'
  Check 'replacing the opener closes its setup without exiting the browser' (!$o.p.HasExited) 'browser remains open'
 } finally {
  if($child){$child.Dispose()}
  if($opener){$opener.Dispose()}
 }
 if($SetupOnly){return}
 Cmd $o 'close:1';Cmd $o ("ext-enable:"+(UserIndex $o)+":0");$e=Wait-Ext $o {param($x) $x.exts[0].enabled -eq 'false'};Cmd $o "navigate-active:$page";Start-Sleep 3;$t=Titles $o
 Check 'turning it off stops it on newly loaded pages' ($e.exts[0].enabled -eq 'false' -and $t -eq 'Page') "enabled=$($e.exts[0].enabled) title=$t"
 Cmd $o "ext-toolbar:$fixtureId"
 Check 'the toolbar excludes disabled extensions and refuses stale activation' (!(Toolbar-Entries $o | Where-Object {$_ -like "$fixtureId;*"}) -and (Ext $o).urls -eq $page) 'disabled entry and direct selection refused'
 Cmd $o ("ext-enable:"+(UserIndex $o)+":1");$e=Wait-Ext $o {param($x) $x.exts[0].enabled -eq 'true'}
 Stop-Owned $o;$o=Start-Owned $data;$e=Wait-Ext $o {param($x) $x.exts.Count -ge 1};Cmd $o "navigate-active:$page";Start-Sleep 3;$t=Titles $o
 Check 'the extension stays installed and on after a restart' ($e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'true' -and $t -eq 'EXT Page') "count=$($e.exts.Count) title=$t"
 Cmd $o ("ext-enable:"+(UserIndex $o)+":0");$e=Wait-Ext $o {param($x) $x.exts[0].enabled -eq 'false'}
 Stop-Owned $o
 # Copy only Raijin-owned extension packages/index into a fresh fixture root: no engine profile/state is copied.
 $fresh=Join-Path $work 'fresh-engine';[void][IO.Directory]::CreateDirectory($fresh)
 Copy-Item (Join-Path $data Extensions) (Join-Path $fresh Extensions) -Recurse
 Copy-Item (Join-Path $data native-extensions.v1) (Join-Path $fresh native-extensions.v1)
 # Bundled unpacked IDs are path-derived too; let the fresh root register its own bundle normally.
 $indexPath=Join-Path $fresh native-extensions.v1
 @(Get-Content $indexPath|Where-Object {$_ -notmatch "`tbuiltin-"})|Set-Content $indexPath
 $o=Start-Owned $fresh;$e=Wait-Ext $o {param($x) $x.exts.Count -ge 1};Cmd $o "navigate-active:$page";Start-Sleep 3;$t=Titles $o
 Check 'lost engine registration restores the saved OFF state' ($e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'false' -and $t -eq 'Page') "count=$($e.exts.Count) title=$t"
 Cmd $o 'ext-dialog';$o.p.Refresh();$main=$o.p.MainWindowHandle;$d=[NativeExtWin]::FindWindowExW($main,[IntPtr]::Zero,'#32770','Extensions');$list=[NativeExtWin]::GetDlgItem($d,951)
 $rows=[int][NativeExtWin]::SendMessageW($list,0x018B,[IntPtr]::Zero,[IntPtr]::Zero)
 Check 'the Extensions management tab lists installed extensions' ($d -ne 0 -and $rows -eq 2 -and [NativeExtWin]::IsWindowEnabled($main)) "rows=$rows"
 Check 'Extensions uses its native route and matching page title' ((Ext $o).urls -like '*raijin://extensions*' -and [NativeExtWin]::Text([NativeExtWin]::GetDlgItem($d,967)) -eq 'Extensions') ([NativeExtWin]::Text([NativeExtWin]::GetDlgItem($main,1)))
 Check 'the Extensions manager has only its own navigation' (@(980..984 | Where-Object {[NativeExtWin]::GetDlgItem($d,$_) -ne [IntPtr]::Zero}).Count -eq 0) 'no shared management page controls'
 $rowHeight=[int64][NativeExtWin]::SendMessageW($list,0x1A1,[IntPtr]::Zero,[IntPtr]::Zero)
 $scale=[NativeExtWin]::GetDpiForWindow($list)/96.0
 Check 'installed extensions use owner-drawn native rows in one card' (([int64][NativeExtWin]::GetWindowLongPtrW($list,-16) -band 0x50) -eq 0x50 -and [Math]::Abs($rowHeight-64*$scale) -le 1) "row height=$rowHeight dpi scale=$scale"
 $user=UserIndex $o;[void][NativeExtWin]::SendMessageW($list,0x186,[IntPtr]$user,[IntPtr]::Zero);[void][NativeExtWin]::SendMessageW($d,0x111,[IntPtr]((1 -shl 16)+951),$list)
 $details=(Compatibility-Details $o $d) -join "`n"
 Check 'installed details show the source, declared permissions and disabled extension status' ($details.Contains('Raijin Test Ext') -and $details.Contains('Unpacked folder') -and $details.Contains('Declared permissions') -and $details.Contains('Enable this extension') -and $details.Contains('Manifest V3') -and $details.Contains('activeTab')) 'actual compatibility dialog'
 $toggle=[NativeExtWin]::GetDlgItem($d,954)
 function Switch-State {[int64][NativeExtWin]::SendMessageW($toggle,0xF0,[IntPtr]::Zero,[IntPtr]::Zero)}
 Check 'the extension switch exposes a stable accessible name and starts off for a disabled extension' (([int64][NativeExtWin]::GetWindowLongPtrW($toggle,-16) -band 0xF) -eq 2 -and [NativeExtWin]::Text($toggle) -eq 'Enable selected extension' -and (Switch-State) -eq 0) 'native two-state checkbox'
 Capture $main 'extension-switch-off'
 $search=[NativeExtWin]::GetDlgItem($d,976)
 [NativeExtWin]::SetText($search,'fixture name absent')
 Check 'a search with no matches hides the extension list and its actions' (![NativeExtWin]::IsWindowVisible($list) -and ![NativeExtWin]::IsWindowVisible($toggle) -and [NativeExtWin]::Text([NativeExtWin]::GetDlgItem($d,975)) -eq 'No matching extensions') "search=$([NativeExtWin]::Text($search)) heading=$([NativeExtWin]::Text([NativeExtWin]::GetDlgItem($d,975))) list=$([NativeExtWin]::IsWindowVisible($list)) switch=$([NativeExtWin]::IsWindowVisible($toggle))"
 [NativeExtWin]::SetText($search,'raijin test ext')
 Check 'search selects the actual matching extension and keeps its engine state' ([int64][NativeExtWin]::SendMessageW($list,0x018B,[IntPtr]::Zero,[IntPtr]::Zero) -eq 1 -and (Switch-State) -eq 0) 'filtered row maps to its extension ID'
 $bounds=[NativeExtWin+R]::new()
 [void][NativeExtWin]::GetWindowRect($list,[ref]$bounds)
 $point=[IntPtr](([int](24*$scale) -shl 16) -bor ($bounds.Rt-$bounds.L-[int](47*$scale)))
 [void][NativeExtWin]::PostMessageW($list,0x201,[IntPtr]1,$point)
 [void][NativeExtWin]::PostMessageW($list,0x202,[IntPtr]::Zero,$point)
 $e=Wait-Ext $o {param($x)$x.exts[0].enabled -eq 'true' -and (Switch-State) -eq 1}
 Check 'the inline row switch turns on the matching extension and exposes the confirmed check state' ($e.exts[0].enabled -eq 'true' -and (Switch-State) -eq 1) $e.status
 Capture $main 'extension-switch-on'
 [NativeExtWin]::SetText($search,'')
 [void][NativeExtWin]::SendMessageW($toggle,0xF5,[IntPtr]::Zero,[IntPtr]::Zero);$e=Wait-Ext $o {param($x)$x.exts[0].enabled -eq 'false' -and (Switch-State) -eq 0}
 Check 'the same switch turns the extension off and clears the check state' ($e.exts[0].enabled -eq 'false' -and (Switch-State) -eq 0) $e.status
 [void][NativeExtWin]::SendMessageW($toggle,0xF5,[IntPtr]::Zero,[IntPtr]::Zero);[void](Wait-Ext $o {param($x)$x.exts[0].enabled -eq 'true' -and (Switch-State) -eq 1})
 $details=(Compatibility-Details $o $d) -join "`n"
 Check 'compatibility details show the selected extension toolbar action after enabling' ($details.Contains('Toolbar popup available') -and $details.Contains('Test the extension')) 'actual compatibility dialog'
 [void][NativeExtWin]::SendMessageW([NativeExtWin]::GetDlgItem($d,959),0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Cmd $o state
 Check 'the page automatic-update choice is saved by the existing guarded preference' ((Get-Content (Join-Path $o.data 'Extensions/update-preferences.v1') -Raw) -eq "enabled=false`n") 'normal owned preference'
 [void][NativeExtWin]::SendMessageW([NativeExtWin]::GetDlgItem($d,959),0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 [void][NativeExtWin]::SendMessageW([NativeExtWin]::GetDlgItem($d,956),0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep 2;$popup=Ext $o;Check-PageHidden $d
 Check 'the page popup action opens the extension once in a separate tab' ($popup.urls -like "*chrome-extension://*/popup.html" -and ($popup.urls -split '\|').Count -eq 3 -and (Titles $o) -like '*Ext Popup*') $popup.urls
 Cmd $o 'close:2';Cmd $o 'ext-dialog'
 Check 'returning from an extension popup restores the management address' ([NativeExtWin]::Text([NativeExtWin]::GetDlgItem($main,1)) -eq 'raijin://extensions') ([NativeExtWin]::Text([NativeExtWin]::GetDlgItem($main,1)))
 Capture $main 'extensions-page'
 Cmd $o settings;Cmd $o 'ext-dialog'
 $gdi=[NativeExtWin]::GetGuiResources($o.p.Handle,0);foreach($i in 1..3){Cmd $o settings;Check-PageHidden $d;Cmd $o 'ext-dialog'};$again=[NativeExtWin]::FindWindowExW($main,[IntPtr]::Zero,'#32770','Extensions')
 Check 'returning to Extensions reuses its page and GDI resources' ($again -eq $d -and [NativeExtWin]::GetGuiResources($o.p.Handle,0) -le $gdi+2 -and [int64][NativeExtWin]::SendMessageW($list,0x188,[IntPtr]::Zero,[IntPtr]::Zero) -eq $user) 'same child window and selected extension'
 $outer=[NativeExtWin+R]::new();[void][NativeExtWin]::GetWindowRect($main,[ref]$outer);[void][NativeExtWin]::MoveWindow($main,$outer.L,$outer.T,900,600,$true);Start-Sleep -Milliseconds 300
 [void][NativeExtWin]::SendMessageW($d,0x115,[IntPtr]7,[IntPtr]::Zero);Cmd $o state;$ps=Parse (Get-Content (Join-Path $o.data native-extension-page-state.txt));$pr=[NativeExtWin+R]::new();$cr=[NativeExtWin+R]::new();[void][NativeExtWin]::GetWindowRect($d,[ref]$pr);[void][NativeExtWin]::GetWindowRect([NativeExtWin]::GetDlgItem($d,965),[ref]$cr)
 Check 'a smaller Extensions page scrolls its final controls into view' ([int]$ps.offset -gt 0 -and $cr.B -le $pr.B -and $cr.T -ge $pr.T) ($ps|ConvertTo-Json -Compress)
 Capture $main 'extensions-small-bottom';[void][NativeExtWin]::MoveWindow($main,$outer.L,$outer.T,$outer.Rt-$outer.L,$outer.B-$outer.T,$true);[void][NativeExtWin]::SendMessageW($d,0x115,[IntPtr]6,[IntPtr]::Zero)
 Cmd $o 'close:0';Cmd $o state
 Check 'closing the last browser page disables extension actions without changing its saved state' (![NativeExtWin]::IsWindowEnabled([NativeExtWin]::GetDlgItem($d,954)) -and [NativeExtWin]::Text([NativeExtWin]::GetDlgItem($d,952)) -like '*Open a website*' -and (Ext $o).exts[0].enabled -eq 'true') 'unavailable profile actions are disabled'
 Cmd $o 'new-tab';Cmd $o 'ext-dialog';for($i=0;$i -lt 60 -and ![NativeExtWin]::IsWindowEnabled([NativeExtWin]::GetDlgItem($d,954));$i++){Cmd $o state;Start-Sleep -Milliseconds 150}
 Check 'a ready browser page restores the existing extension actions' ([NativeExtWin]::IsWindowEnabled([NativeExtWin]::GetDlgItem($d,954))) 'same management page'
 [void][NativeExtWin]::SendMessageW($d,0x10,[IntPtr]::Zero,[IntPtr]::Zero);Cmd $o state;$ps=Parse (Get-Content (Join-Path $o.data native-extension-page-state.txt));Check 'closing Extensions through WM_CLOSE releases its native page' ($ps.open -eq 'false') ($ps|ConvertTo-Json -Compress)
 Cmd $o ("ext-remove:"+(UserIndex $o)+"");$e=Wait-Ext $o {param($x) $x.exts.Count -eq 0}
 Check 'removing takes it out of the engine and Raijin''s list' ($e.exts.Count -eq 0 -and $e.index -eq '0' -and $e.status -eq 'Removed.') "count=$($e.exts.Count) status=$($e.status)"
 Stop-Owned $o
 $pv=Start-Owned (Join-Path $work 'private') -Private;Cmd $pv "ext-add:$ext";$e=Ext $pv
 Check 'private windows have no extensions' ($e.status -eq 'Extensions are available only in a normal Raijin window.' -and $e.exts.Count -eq 0) $e.status
 Cmd $pv "ext-toolbar:$fixtureId"
 Check 'the private toolbar exposes no managed extension actions' (!(Toolbar-Entries $pv) -and (Ext $pv).urls -notmatch 'chrome-extension://') 'no private extension action'
 Cmd $pv 'ext-toolbar-open';$pv.p.Refresh();$privatePage=[NativeExtWin]::FindWindowExW($pv.p.MainWindowHandle,[IntPtr]::Zero,'#32770','Extensions');Cmd $pv state
 Check 'opening Extensions from the private toolbar creates a standalone page' ($privatePage -ne 0 -and @(980..984 | Where-Object {[NativeExtWin]::GetDlgItem($privatePage,$_) -ne [IntPtr]::Zero}).Count -eq 0) 'no shared management page controls'
 Check 'private Extensions is informational and hides install, update and compatibility controls' ($privatePage -ne 0 -and ![NativeExtWin]::IsWindowVisible([NativeExtWin]::GetDlgItem($privatePage,953)) -and ![NativeExtWin]::IsWindowVisible([NativeExtWin]::GetDlgItem($privatePage,960)) -and ![NativeExtWin]::IsWindowVisible([NativeExtWin]::GetDlgItem($privatePage,972)) -and [NativeExtWin]::Text([NativeExtWin]::GetDlgItem($privatePage,958)) -like '*normal profile*' -and !(Test-Path (Join-Path $pv.data Extensions/update-preferences.v1))) 'owned private page'
 Capture $pv.p.MainWindowHandle 'extensions-private';Stop-Owned $pv
 $lazy=Start-Owned (Join-Path $work lazy) -Lazy;Cmd $lazy 'ext-dialog';$lazy.p.Refresh();$lazyPage=[NativeExtWin]::FindWindowExW($lazy.p.MainWindowHandle,[IntPtr]::Zero,'#32770','Extensions');$lazyRows=0
 for($i=0;$i -lt 80 -and $lazyRows -lt 1;$i++){Cmd $lazy state;$lazyRows=[int][NativeExtWin]::SendMessageW([NativeExtWin]::GetDlgItem($lazyPage,951),0x18B,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 150}
 Check 'opening Extensions initializes the lazy home controller and lists built-ins' ($lazyRows -ge 1 -and [NativeExtWin]::IsWindowVisible($lazyPage)) "rows=$lazyRows";Stop-Owned $lazy
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned fixture extension, owned windows/data and a loopback page. The permission review question and folder picker are not driven (fixture channel installs after review). Page lifetime, actual toggle, standard list, small-window scrolling, private information page and lazy-home initialization are checked. Store installs, updates and real third-party extensions are not covered.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
