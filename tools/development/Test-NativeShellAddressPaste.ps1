[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Address-bar suggestions after paste (addressbar.rs note_before/after_message), end to end in an owned window (fault-injection build: the
# addressbar::timing log counts refreshes). History holds loopback addresses only and a loopback server answers them, so Enter is checked
# without any public navigation. Real keystrokes are sent only after the exact owned window is verified foreground.
# Clipboard: Windows Sandbox cannot run WebView2 apps on this image (0x80070002), so the host clipboard is used ONLY when it is empty
# (format count 0; nothing is read), test data is marked excluded from clipboard history and cloud clipboard, and it is cleared at the end.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Windows.Forms
if(-not ('PasteWin' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;using System.Text;public static class PasteWin{[DllImport("user32.dll")]public static extern int CountClipboardFormats();[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowExW(IntPtr p,IntPtr after,string cls,string title);[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int SendMessageW(IntPtr h,int m,IntPtr w,StringBuilder l);[DllImport("user32.dll")]public static extern int SendMessageW(IntPtr h,int m,out int w,out int l);[DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);public delegate bool CB(IntPtr h,IntPtr l);[DllImport("user32.dll")]public static extern bool EnumWindows(CB f,IntPtr l);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);[DllImport("user32.dll")]public static extern bool OpenClipboard(IntPtr h);[DllImport("user32.dll")]public static extern bool EmptyClipboard();[DllImport("user32.dll")]public static extern bool CloseClipboard();
 public static bool PopupVisible(uint pid){bool v=false;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid){var sb=new StringBuilder(64);GetClassNameW(h,sb,64);if(sb.ToString()=="RaijinSuggestions"&&IsWindowVisible(h))v=true;}return true;},IntPtr.Zero);return v;}
 public static bool Empty(){for(int i=0;i<20;i++){if(OpenClipboard(IntPtr.Zero)){bool ok=EmptyClipboard();CloseClipboard();return ok;}System.Threading.Thread.Sleep(50);}return false;}}'}
if([PasteWin]::CountClipboardFormats() -ne 0){throw 'The clipboard is not empty: refusing to use it (nothing was read or changed). Empty it and run again.'}
function Clip([string]$t){$d=New-Object Windows.Forms.DataObject;$d.SetText($t,[Windows.Forms.TextDataFormat]::UnicodeText)
 foreach($f in 'ExcludeClipboardContentFromMonitorProcessing','CanIncludeInClipboardHistory','CanUploadToCloudClipboard'){$d.SetData($f,[IO.MemoryStream]::new([BitConverter]::GetBytes([int]0)))}
 [Windows.Forms.Clipboard]::SetDataObject($d,$true)}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$port=Free-Port;$base="http://127.0.0.1:$port"
$reqLog=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA ('RaijinDevTests\native-address-paste-requests-'+[guid]::NewGuid().ToString('N').Substring(0,8)+'.txt')))
$srv=Start-Job -ArgumentList $port,$reqLog -ScriptBlock{param($port,$reqLog);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start()
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};while($x=$r.ReadLine()){}
  $p=($line -split ' ')[1];[IO.File]::AppendAllText($reqLog,"$p`n");$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>at $p</title><h1>$p</h1>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$data=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA ('RaijinDevTests\native-address-paste-'+[guid]::NewGuid().ToString('N').Substring(0,8))));[void][IO.Directory]::CreateDirectory($data)
$hist="RaijinNativeHistory=2`n"+((1..6|ForEach-Object{"$base/stale-$_`t$(1790000000-$_)`tStale page $_"}) -join "`n")+"`n";[IO.File]::WriteAllText((Join-Path $data native-history.v1),$hist,[Text.UTF8Encoding]::new($false))
function Cmd($v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 200 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 25}}
function Refreshes{Cmd 'state';Start-Sleep -Milliseconds 150;$f=Join-Path $data native-address-timing.txt;if(Test-Path $f){@([IO.File]::ReadAllLines($f)|Where-Object{$_ -like 'typed=*'}).Count}else{0}}
function Keys($k){Use-Foreground $p $h;[Windows.Forms.SendKeys]::SendWait($k);Start-Sleep -Milliseconds 250}
function Edit{FindEdit}
function FindEdit{[PasteWin]::FindWindowExW($h,[IntPtr]::Zero,'Edit',[NullString]::Value)}
function Text{$sb=New-Object Text.StringBuilder 8192;[void][PasteWin]::SendMessageW((FindEdit),0x0D,[IntPtr]8192,$sb);$sb.ToString()}
function Sel{$a=0;$b=0;[void][PasteWin]::SendMessageW((FindEdit),0xB0,[ref]$a,[ref]$b);"$a-$b"}
function Popup{[PasteWin]::PopupVisible([uint32]$p.Id)} # by class within Raijin's process (FindWindowW would get "" for a $null title)
function Clear-Bar{Keys '^l';Keys '{DEL}';Keys '{ESC}'}
function Requests{if(Test-Path $reqLog){@([IO.File]::ReadAllLines($reqLog))}else{@()}}
function TabUrl{Cmd 'state';Start-Sleep -Milliseconds 200;(@([IO.File]::ReadAllLines((Join-Path $data native-state.txt))|Where-Object{$_ -like 'tab=*' -and $_ -match ';active=true;'})[0])}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$h=Wait-Window $p 30;Place $h
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 3
 Cmd "navigate-active:$base/start";Start-Sleep 2
 # 1. Ctrl+V into an empty bar, with matching history
 Clear-Bar;$n0=Refreshes;Clip "$base/stale";Keys '^v';Start-Sleep -Milliseconds 300;$n1=Refreshes;$t=Text
 Check 'Ctrl+V into an empty bar refreshes the list exactly once' ($n1-$n0 -eq 1) "refreshes=$($n1-$n0)"
 Check 'the pasted text is kept as pasted, caret at its end, no inline completion' ($t -eq "$base/stale" -and (Sel) -eq "$($t.Length)-$($t.Length)") "text=$t sel=$(Sel)"
 Check 'the suggestion list is shown for the pasted text' (Popup) 'popup visible'
 # 2. Ctrl+V replacing selected text
 Clear-Bar;Keys 'zzz';Keys '^a';$n0=Refreshes;Clip "$base/stale-3";Keys '^v';Start-Sleep -Milliseconds 300;$n1=Refreshes;$t=Text
 Check 'Ctrl+V over a selection replaces it and refreshes once' ($t -eq "$base/stale-3" -and $n1-$n0 -eq 1 -and (Sel) -eq "$($t.Length)-$($t.Length)") "text=$t refreshes=$($n1-$n0) sel=$(Sel)"
 # 3. Paste with no matching suggestion
 Clear-Bar;$n0=Refreshes;Clip 'qqzzxx no match here';Keys '^v';Start-Sleep -Milliseconds 300;$n1=Refreshes
 Check 'a paste with no matching suggestion refreshes once and keeps the text' ((Text) -eq 'qqzzxx no match here' -and $n1-$n0 -eq 1) "text=$(Text) refreshes=$($n1-$n0)"
 # 4. Shift+Insert and the edit's context menu (Shift+F10, then P)
 Clear-Bar;$n0=Refreshes;Clip "$base/stale-2";Keys '+{INSERT}';Start-Sleep -Milliseconds 300;$n1=Refreshes
 Check 'Shift+Insert pastes and refreshes once' ((Text) -eq "$base/stale-2" -and $n1-$n0 -eq 1) "text=$(Text) refreshes=$($n1-$n0)"
 Clear-Bar;$n0=Refreshes;Clip "$base/stale-4";Keys '+{F10}';Start-Sleep -Milliseconds 400;Keys 'p';Keys '{ENTER}';Start-Sleep -Milliseconds 300;$n1=Refreshes
 Check 'the context menu Paste refreshes once' ((Text) -eq "$base/stale-4" -and $n1-$n0 -eq 1) "text=$(Text) refreshes=$($n1-$n0)"
 # 5. Undo (Ctrl+Z) after a paste: the text returns; the typing/deletion refresh rules are unchanged (no extra refresh)
 $n0=Refreshes;Keys '^z';Start-Sleep -Milliseconds 300;$n1=Refreshes
 Check 'Ctrl+Z undoes the paste without an extra or duplicate refresh' ((Text) -ne "$base/stale-4" -and $n1-$n0 -eq 0) "text=$(Text) refreshes=$($n1-$n0)"
 # 6. Ordinary typing still refreshes per character with inline completion
 Clear-Bar;$n0=Refreshes;foreach($c in '127.0'.ToCharArray()){Keys ([string]$c)};$n1=Refreshes;$t=Text
 Check 'typing still refreshes once per character and completes inline' ($n1-$n0 -eq 5 -and $t.StartsWith("127.0.0.1:$port") -and (Sel).Split('-')[0] -eq '5') "refreshes=$($n1-$n0) text=$t sel=$(Sel)"
 # 7. A highlighted suggestion must not win over pasted text: highlight a row, select all, paste another address, Enter
 # Paste and Enter go out as one input sequence (no pause between them), then the result is awaited.
 Clear-Bar;foreach($c in '127.0'.ToCharArray()){Keys ([string]$c)};Keys '{DOWN}';$high=Text;$highPath='/'+(($high -split '/',2)[1]);Keys '^a';Clip "$base/pasted-target"
 Check 'a loopback history suggestion other than the paste target is highlighted and shown in the address bar before the paste' ($high.StartsWith("127.0.0.1:$port/") -and $highPath -ne '/pasted-target' -and (Popup)) "highlighted=$high"
 $r0=(Requests).Count;Use-Foreground $p $h;[Windows.Forms.SendKeys]::SendWait('^v{ENTER}')
 for($i=0;$i -lt 60 -and @(Requests|Select-Object -Skip $r0|Where-Object{$_ -eq '/pasted-target'}).Count -eq 0;$i++){Start-Sleep -Milliseconds 100};Start-Sleep -Milliseconds 800
 $during=@(Requests|Select-Object -Skip $r0);$shown=Text
 Check 'Enter immediately after a paste requests the pasted address and never the highlighted one' (@($during|Where-Object{$_ -eq '/pasted-target'}).Count -ge 1 -and @($during|Where-Object{$_ -eq $highPath}).Count -eq 0) "highlighted=$highPath requests=$($during -join ',')"
 Check 'after Enter the address bar shows the pasted address (the page that loaded)' ($shown -eq "$base/pasted-target" -or $shown -eq "127.0.0.1:$port/pasted-target") "address=$shown"
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 $script:clipboardEmptied=[PasteWin]::Empty();$script:clipboardFormatsAfter=[PasteWin]::CountClipboardFormats() # Win32 EmptyClipboard; nothing is read
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}
 Stop-Job $srv;Remove-Job $srv;Remove-Item $reqLog -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();clipboard='host clipboard used only when empty; test data excluded from history/cloud; emptied afterwards';clipboardFormatsAfter=$script:clipboardFormatsAfter}|ConvertTo-Json -Depth 4|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success -AutoSize|Out-String -Width 200
