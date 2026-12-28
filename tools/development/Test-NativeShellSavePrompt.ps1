[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$FocusReturn)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class SavePromptProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,StringBuilder b);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string b);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static string Text(IntPtr h){var b=new StringBuilder(32768);SendMessageW(h,13,(IntPtr)b.Capacity,b);return b.ToString();}
 public static string Windows(int pid){var found=new System.Collections.Generic.List<string>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h))found.Add(Text(h));return true;},IntPtr.Zero);return String.Join(" | ",found);}
 public static IntPtr Dialog(int pid){var found=IntPtr.Zero;var count=0;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(128);GetClassNameW(h,b,128);if(p==pid&&b.ToString()=="#32770"&&IsWindowVisible(h)&&Text(h)=="Save download"){found=h;count++;}return true;},IntPtr.Zero);if(count>1)throw new Exception("Concurrent download save dialogs");return found;}
 public static IntPtr Filename(IntPtr dialog,string name){var found=IntPtr.Zero;var count=0;EnumChildWindows(dialog,(h,l)=>{var b=new StringBuilder(128);GetClassNameW(h,b,128);if(b.ToString()=="Edit"&&IsWindowVisible(h)&&Text(h)==name){found=h;count++;}return true;},IntPtr.Zero);if(count!=1)throw new Exception("Expected one owned filename field, found "+count);return found;}
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool repaint);
 [DllImport("user32.dll")]public static extern int GetWindowLongW(IntPtr h,int i);
 [DllImport("user32.dll")]static extern bool GetGUIThreadInfo(uint thread,ref Gui info);
 [StructLayout(LayoutKind.Sequential)]struct Gui{public int size,flags;public IntPtr active,focus,capture,menu,move,caret;public R bounds;}
 public static IntPtr Focus(IntPtr browser){uint pid;var thread=GetWindowThreadProcessId(browser,out pid);var info=new Gui{size=Marshal.SizeOf(typeof(Gui))};return GetGUIThreadInfo(thread,ref info)?info.focus:IntPtr.Zero;}
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 public static IntPtr Owned(int pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(128);GetClassNameW(h,b,128);if(p==pid&&b.ToString()=="RaijinNativeShell"){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Control(IntPtr root,int id){IntPtr found=IntPtr.Zero;EnumChildWindows(root,(h,l)=>{if(GetDlgCtrlID(h)==id){found=h;return false;}return true;},IntPtr.Zero);return found;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$server=$null;$socket=$null;$main=[IntPtr]::Zero;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-save-prompt-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
function Cmd($text){$f=Join-Path $script:data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Fixture timeout: $text"};Start-Sleep -Milliseconds 150}
function State{Cmd state;Get-Content (Join-Path $data native-downloads-state.txt) -Raw}
function Wait-Dialog{for($i=0;$i -lt 100;$i++){$h=[SavePromptProbe]::Dialog($p.Id);if($h -ne 0){return $h};Start-Sleep -Milliseconds 150};throw ('Save download dialog unavailable: '+[SavePromptProbe]::Windows($p.Id))}
function Cancel-Dialog($h){if($h -ne [SavePromptProbe]::Dialog($p.Id)){throw 'Owned save dialog changed'};$button=[SavePromptProbe]::Control($h,2);if(!$button){throw 'Missing native Cancel'};[void][SavePromptProbe]::PostMessageW($button,0xF5,0,0);for($i=0;$i -lt 60 -and [SavePromptProbe]::Dialog($p.Id) -eq $h;$i++){Start-Sleep -Milliseconds 100}}
function Save-Dialog($h,$name,$path){if($h -ne [SavePromptProbe]::Dialog($p.Id)){throw 'Owned save dialog changed'};$edit=[SavePromptProbe]::Filename($h,$name);[void][SavePromptProbe]::SendMessageW($edit,12,0,$path);$button=[SavePromptProbe]::Control($h,1);if(!$button){throw 'Missing native Save'};[void][SavePromptProbe]::PostMessageW($button,0xF5,0,0);for($i=0;$i -lt 60 -and [SavePromptProbe]::Dialog($p.Id) -eq $h;$i++){Start-Sleep -Milliseconds 100}}
function Trigger($name,$which=$socket){[void](Cdp $which ([ref]$script:seq) Page.navigate @{url="http://127.0.0.1:$port/$name"})}
function Wait-Complete($path){$state='';for($i=0;$i -lt 100;$i++){$state=State;if($state -match ('state=2;[^
]*path='+[regex]::Escape($path)+'(?:;|
?
|$)')){return $state};Start-Sleep -Milliseconds 150};throw "Download did not complete: $state"}
function Click($id){$h=[SavePromptProbe]::Control($main,$id);if(!$h){throw "Missing control $id"};[void][SavePromptProbe]::SendMessageW($h,0xF5,0,0);Start-Sleep -Milliseconds 150}
function Launch($private){$script:data=Join-Path $work profile;[void][IO.Directory]::CreateDirectory($data);$debug=Port;$script:debugPort=$debug;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug";$launchArgs=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-download-save-dialog');if($private){$launchArgs+='--inprivate'};$script:p=Start-Process $NativeExe -ArgumentList $launchArgs -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $target=$null;for($i=0;$i -lt 100 -and !$target;$i++){Start-Sleep -Milliseconds 150;try{$target=@((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 1)|Where-Object type -eq page)[0]}catch{}}
 if(!$target){throw 'Owned WebView target unavailable'};$script:targetId=$target.id;$script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:seq=0
 [void](Cdp $socket ([ref]$script:seq) Page.navigate @{url="http://127.0.0.1:$port/page"});Start-Sleep -Milliseconds 700;$script:main=[SavePromptProbe]::Owned($p.Id)
}
function Stop-Browser{if($socket){$socket.Dispose();$script:socket=$null};if($p){$h=[SavePromptProbe]::Dialog($p.Id);if($h){Cancel-Dialog $h};Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000);$script:p=$null}}
try{
 $port=Port;$server=Start-Job -ArgumentList $port,$work -ScriptBlock{param($port,$work)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'ready')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};while($r.ReadLine()){};$path=($line -split ' ')[1]
 if($path -eq '/page'){$body=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned save fixture</title><h1>Download fixture</h1>');$type='text/html'}else{$body=[byte[]]::new(65536);for($i=0;$i -lt $body.Length;$i++){$body[$i]=$i%251};$type='application/octet-stream'}
 $head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length);$s.Write($body,0,$body.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 Launch $false
 if($FocusReturn){
  Use-Foreground $p $main
  $focusBefore=[SavePromptProbe]::Control($main,1)
  [void][SavePromptProbe]::PostMessageW($focusBefore,0x0201,[IntPtr]1,[IntPtr]5)
  Start-Sleep -Milliseconds 200
  Check 'the browser address field owns focus before Save As' ($focusBefore -ne 0 -and [SavePromptProbe]::Focus($main) -eq $focusBefore) 'owned address field'
 }
 Trigger cancel.bin;$dialog=Wait-Dialog
 Check 'default ask-where-to-save opens the native Windows save dialog' ($dialog -ne 0) 'owned download-start deferral'
 $filename=[SavePromptProbe]::Filename($dialog,'cancel.bin');Check 'save dialog preserves the suggested filename' ($filename -ne 0) 'cancel.bin'
 Check 'no completed file appears before accepting the save prompt' (!(Test-Path (Join-Path $data downloads/cancel.bin))) 'deferred transfer'
 Cancel-Dialog $dialog;$state=State
 Check 'Cancel creates no download-history row or completed file' ($state -notmatch '(?m)^d=' -and !(Test-Path (Join-Path $data downloads/cancel.bin))) $state
 if($FocusReturn){Check 'Cancel returns focus to the initiating address field' ([SavePromptProbe]::Focus($main) -eq $focusBefore) 'native focus after picker'}
 $chosenFolder=Join-Path $data 'Chosen folder';[void][IO.Directory]::CreateDirectory($chosenFolder);$chosen=Join-Path $chosenFolder chosen.bin
 Trigger suggested.bin;$dialog=Wait-Dialog;Save-Dialog $dialog suggested.bin $chosen;$state=Wait-Complete $chosen
 $expected=[byte[]]::new(65536);for($i=0;$i -lt $expected.Length;$i++){$expected[$i]=$i%251};$hasher=[Security.Cryptography.SHA256]::Create();try{$sha=[BitConverter]::ToString($hasher.ComputeHash($expected)).Replace('-','')}finally{$hasher.Dispose()}
 Check 'accepted save completes with exact fixture content at the chosen path' ((Test-Path $chosen) -and (Get-FileHash $chosen).Hash -eq $sha) $state
 if($FocusReturn){Check 'Save returns focus to the initiating address field' ([SavePromptProbe]::Focus($main) -eq $focusBefore) 'native focus after picker'}
 $pref=Get-Content (Join-Path $data native-preferences.v1) -Raw;$folder=[regex]::Match($pref,'(?m)^lastDownloadFolder=(.*)$').Groups[1].Value|ConvertFrom-Json
 Check 'normal settings remember the chosen download folder' ($folder -eq $chosenFolder) $folder
 Trigger again.bin;$dialog=Wait-Dialog;Cancel-Dialog $dialog
 Check 'a subsequent prompt can be canceled without losing completed history' ((State) -match 'path=.*chosen.bin' -and (State) -notmatch 'path=.*again.bin') 'previous completed transfer retained'
 # Two source controllers request downloads while one save prompt is already modal.
 [IO.File]::WriteAllText((Join-Path $data open.txt),"http://127.0.0.1:$port/page`n");Start-Sleep -Seconds 1;Cmd state
 $second=$null;for($i=0;$i -lt 50 -and !$second;$i++){try{$second=@((Invoke-RestMethod "http://127.0.0.1:$debugPort/json" -TimeoutSec 1)|Where-Object { $_.type -eq 'page' -and $_.id -ne $targetId})[0]}catch{};Start-Sleep -Milliseconds 100}
 if(!$second){throw 'Second owned controller unavailable'};$socket2=[Net.WebSockets.ClientWebSocket]::new();[void]$socket2.ConnectAsync([Uri]$second.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 try{
  Trigger queued-first.bin;$dialog=Wait-Dialog;Trigger queued-second.bin $socket2
  $queue='';for($i=0;$i -lt 50 -and $queue -notmatch 'queued=1;';$i++){Cmd state;$queue=Get-Content (Join-Path $data native-download-start-state.txt) -Raw;Start-Sleep -Milliseconds 100}
  Check 'simultaneous starts serialize into one active save dialog' ($queue -match 'choosing=true;queued=1;active=true;sourcePresent=true' -and [SavePromptProbe]::Dialog($p.Id) -eq $dialog) $queue
  Cancel-Dialog $dialog;$next=Wait-Dialog;$nextEdit=[SavePromptProbe]::Filename($next,'queued-second.bin');Check 'canceling the first prompt advances the queued download' ($nextEdit -ne [IntPtr]::Zero) 'second suggested filename observed';Cancel-Dialog $next
  $state=State;Check 'canceling both serialized prompts leaves completed history intact' ($state -match 'path=.*chosen.bin' -and $state -notmatch 'path=.*queued-') $state
  Trigger closed-source.bin;$dialog=Wait-Dialog;Cmd 'close:0';Cancel-Dialog $dialog;$state=State
  Check 'closing a source tab with a pending picker cancels without a tracked transfer' ($state -notmatch 'path=.*closed-source.bin' -and (Get-Content (Join-Path $data native-download-start-state.txt) -Raw) -match 'queued=0;active=false') $state
 }finally{$socket2.Dispose()}
 # Source 0 was closed; reconnect to the remaining actual controller.
 $socket.Dispose();$script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$socket.ConnectAsync([Uri]$second.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
 Cmd settings;Click 372;Cmd 'select:0';Trigger automatic.bin;$automatic=Join-Path $data downloads/automatic.bin;$state=Wait-Complete $automatic
 Check 'turning ask off uses the runtime download path with no picker' ([SavePromptProbe]::Dialog($p.Id) -eq 0 -and (Get-FileHash $automatic).Hash -eq $sha) $state
 Stop-Browser;$prefFile=Join-Path $data native-preferences.v1;$before=(Get-FileHash $prefFile).Hash
 Launch $true;Cmd settings;Click 372;Cmd 'select:0';Trigger private.bin;$dialog=Wait-Dialog;$private=Join-Path $chosenFolder private.bin;Save-Dialog $dialog private.bin $private;$state=Wait-Complete $private
 Check 'private save prompt completes without writing normal preferences or download history' ((Get-FileHash $private).Hash -eq $sha -and (Get-FileHash $prefFile).Hash -eq $before -and (State) -notmatch 'path=.*chosen.bin') $state
 # Orderly application exit while the save dialog owns the message loop.
 Trigger exit-pending.bin;$dialog=Wait-Dialog;Cmd exit
 Check 'orderly exit completes pending deferrals and closes the picker' ($p.WaitForExit(10000) -and [SavePromptProbe]::Dialog($p.Id) -eq [IntPtr]::Zero) 'owned shutdown path'
 Stop-Browser
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old;if($server){Stop-Job $server;Remove-Job $server}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned loopback bytes, real WebView download-start deferrals and Windows Common Item Save dialogs; filename WM_SETTEXT and native Save/Cancel buttons only in the verified owned dialog. Completion state/content hash, normal remembered folder, ask-off automatic path, private preference/history isolation, simultaneous prompt serialization, source-tab closure and shutdown while modal. No global input or personal paths.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
