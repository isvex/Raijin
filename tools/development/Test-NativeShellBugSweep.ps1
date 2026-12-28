[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Regressions for the 2026-12 bug hunt, on OWNED disposable profiles with a loopback server (fault-injection build). Every check is recorded
# even after a failure, so an older build shows which of these it still has. Real clicks and the one key chord are sent only while the owned
# test window is verified foreground (and, for a click, under the cursor); the cursor is put back.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class SweepWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool ClientToScreen(IntPtr h,ref POINT p);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool BringWindowToTop(IntPtr h);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,IntPtr p);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool f);
 public static void Front(IntPtr h){uint fg=GetWindowThreadProcessId(GetForegroundWindow(),IntPtr.Zero);uint me=GetCurrentThreadId();bool a=fg!=me&&AttachThreadInput(me,fg,true);BringWindowToTop(h);SetForegroundWindow(h);if(a)AttachThreadInput(me,fg,false);}
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint f);
 public static IntPtr RootAt(int x,int y){return GetAncestor(WindowFromPoint(new POINT{X=x,Y=y}),2);}
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern bool GetCursorPos(out POINT p);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll")]static extern void keybd_event(byte k,byte s,uint f,UIntPtr e);
 public delegate bool Each(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Each f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Each f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern uint GetClassLongW(IntPtr h,int i);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int c,uint f);
 public static IntPtr Control(IntPtr main,int id){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{if(GetDlgCtrlID(h)==id){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Top(int pid,string cls){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p!=pid||!IsWindowVisible(h))return true;var s=new StringBuilder(128);GetClassNameW(h,s,128);if(s.ToString()==cls){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static bool Chord(IntPtr main,byte[] keys){if(GetForegroundWindow()!=main)return false;foreach(var k in keys)keybd_event(k,0,0,UIntPtr.Zero);for(int i=keys.Length-1;i>=0;i--)keybd_event(keys[i],0,2,UIntPtr.Zero);return true;}
}
'@
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
$base="http://127.0.0.1:$port";$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/sweep-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($root);$log=Join-Path $root hits.txt
$serve={param($port,$log)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();Write-Output 'listening'
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000
  try{$s=$c.GetStream();$s.ReadTimeout=3000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();if(!$line){continue};$cookie='';while(($h=$r.ReadLine())){if($h -like 'Cookie:*'){$cookie=$h}}
   $path=($line -split ' ')[1];[IO.File]::AppendAllText($log,"$path`n");$extra='';$type='text/html';$name=$path.Trim('/')
   if($path -eq '/drop.bin'){ # always breaks after 256 KB of 4 MB, resumable
    $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=drop.bin`r`nContent-Length: 4194304`r`nAccept-Ranges: bytes`r`nETag: `"a`"`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write((New-Object byte[] 262144),0,262144);$s.Flush();Start-Sleep -Milliseconds 600;$c.Client.LingerState=New-Object Net.Sockets.LingerOption($true,0);continue}
   if($path -like '*.zip'){$type='application/octet-stream';$extra="Content-Disposition: attachment; filename=$name`r`n";$body='x'*2000}
   elseif($path -eq '/set'){$extra="Set-Cookie: sweep=1; Path=/; Max-Age=86400`r`n";$body='<!doctype html><title>set</title>'}
   elseif($path -eq '/check'){$body="<!doctype html><title>cookie=$(if($cookie -match 'sweep=1'){'yes'}else{'no'})</title>"}
   elseif($path -eq '/long'){$body="<!doctype html><title>long</title><script src='/ads?client=raijin-test&short=1'></script><script>const add=(u)=>{const s=document.createElement('script');s.src=u;document.head.append(s)};add('/ads?client=raijin-test&long='+'x'.repeat(9000));add('/plain.js?long='+'x'.repeat(9000))</script>"}
   elseif($path -eq '/place'){$body="<!doctype html><title>place</title><body style='margin:0'><script>setInterval(()=>document.title='at '+screenX+' '+screenY,100)</script>"}
   elseif($path -eq '/opener'){$body="<!doctype html><title>opener</title><body style='margin:0;height:100vh'><script>document.body.onclick=()=>open('/popup','p','width=520,height=420')</script>"}
   elseif($path -eq '/popup'){$body="<!doctype html><title>popup</title><input autofocus><script>let n=0;setInterval(()=>{if(document.hasFocus()&&!n){n=1;fetch('/popup-focus')}},100)</script>"}
   elseif($path -eq '/fs'){$body="<!doctype html><title>FS idle</title><body style='margin:0'><div id=p style='width:100vw;height:100vh;background:#0a6'></div><script>document.addEventListener('fullscreenchange',()=>document.title=document.fullscreenElement?'FS on':'FS off');p.onclick=()=>p.requestFullscreen()</script>"}
   else{$body="<!doctype html><title>page $name</title><p>$name</p>"}
   $b=[Text.Encoding]::UTF8.GetBytes($body);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`nCache-Control: no-store`r`n${extra}Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length)
  }catch{}finally{try{$c.Close()}catch{}}}}finally{$l.Stop()}}
$running=[Collections.Generic.List[object]]::new()
function New-Data($n){$d=Join-Path $root $n;[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 150;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Cmd $o 'state';$o}
function Cmd($o,$t){Send-NativeCommand $o.p $o.data $t}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function State($o,$file){Cmd $o 'state';for($i=0;$i -lt 20;$i++){try{return [IO.File]::ReadAllText((Join-Path $o.data $file))}catch{Start-Sleep -Milliseconds 50}}}
function Field($line,$name){if($line -match "(?:^|;)$name=([^;\r\n]*)"){$matches[1]}else{''}}
function Tabs($o){,@((State $o native-state.txt) -split "`n"|?{$_ -like 'tab=*'})}
function Rows($o){,@((State $o native-downloads-state.txt) -split "`n"|?{$_ -like 'd=*'})}
function Title($o){$o.p.Refresh();$o.p.MainWindowTitle}
function Until([scriptblock]$c,[int]$seconds=15){$w=[Diagnostics.Stopwatch]::StartNew();do{if(& $c){return $true};Start-Sleep -Milliseconds 100}while($w.Elapsed.TotalSeconds -lt $seconds);$false}
function Go($o,$path){Cmd $o "navigate-active:$base$path"}
# The server job appends while this reads, so the file is opened for shared writing.
function Lines{if(!(Test-Path $log)){return};$fs=[IO.FileStream]::new($log,'Open','Read','ReadWrite');try{[IO.StreamReader]::new($fs).ReadToEnd() -split "\r?\n"|?{$_}}finally{$fs.Dispose()}}
function Hits($path){if(Test-Path $log){@(Lines|?{$_ -eq $path}).Count}else{0}}
function Click($o,$x,$y,[IntPtr[]]$also=@()){$h=$o.p.MainWindowHandle;if([SweepWin]::RootAt($x,$y) -ne $h){return 'not clicked: another window is there'};[void][SweepWin]::SetCursorPos($x,$y);Start-Sleep -Milliseconds 150
 if([SweepWin]::RootAt($x,$y) -ne $h){return 'not clicked: another window is there'};[SweepWin]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 40;[SweepWin]::mouse_event(4,0,0,0,[UIntPtr]::Zero);'clicked'}
function Front($o){for($i=0;$i -lt 10;$i++){[SweepWin]::Front($o.p.MainWindowHandle);Start-Sleep -Milliseconds 150;if([SweepWin]::GetForegroundWindow() -eq $o.p.MainWindowHandle){return $true}};$false}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$failure=$null;$cursor=New-Object SweepWin+POINT;[void][SweepWin]::GetCursorPos([ref]$cursor)
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port,$log;[void](Until {'listening' -in @(Receive-Job $server -Keep)})

 # 1. Clear browsing data while no tab has a page.
 $o=Start-Owned (New-Data clear);Go $o '/set';[void](Until {(Title $o) -like '*set*'});Go $o '/check';[void](Until {(Title $o) -like '*cookie=*'});$had=Title $o
 Cmd $o "new-tab`nclose:0";$only=Tabs $o;Cmd $o 'clear-data:128';$done=Until {(Field (State $o native-tools-state.txt) 'clearData') -like 'cleared:128:0*'} 10;$last=Field (State $o native-tools-state.txt) 'clearData'
 Go $o '/check';[void](Until {(Title $o) -like '*cookie=*'});$now=Title $o
 Check 'clearing cookies works while only a new tab is open' ($had -like '*cookie=yes*' -and $only.Count -eq 1 -and (Field $only[0] 'home') -eq 'true' -and $done -and $now -like '*cookie=no*') "before=$had; result=$last; after=$now"

 # 1b. A very long address is still checked against the filters; an ordinary long one still loads.
 Go $o '/long';[void](Until {@(Lines|?{$_ -like '/plain.js*'}).Count} 8);Start-Sleep -Milliseconds 500;$ads=@(Lines|?{$_ -like '/ads?*'});$plain=@(Lines|?{$_ -like '/plain.js*'}).Count
 Check 'an ad request with a very long address is blocked' ($ads.Count -eq 0 -and $plain -ge 1) "ad requests that reached the server=$($ads.Count) of 2; ordinary long request=$plain"

 # 2. An address the engine refuses.
 Cmd $o 'navigate-active:http://a b/';$ended=Until {(Field (Tabs $o)[0] 'loading') -eq 'false'} 5
 Check 'an address the engine refuses does not leave the tab loading' $ended (Field (Tabs $o)[0] 'loading')

 # 3. An interrupted download can be canceled.
 Go $o '/drop.bin';$r=$null;$stuck=Until {$script:r=Rows $o;$r.Count -and (Field $r[0] 'actions') -eq 'Resume+Cancel'} 60
 if($stuck){Cmd $o 'download-cancel:0';$gone=Until {$script:r=Rows $o;$r.Count -and (Field $r[0] 'actions') -notmatch 'Resume|Cancel'} 5}
 Check 'Cancel ends an interrupted download' ($stuck -and $gone) "interrupted=$stuck; $($r -join ' | ')"
 Stop-Owned $o

 # 4. Two windows share one downloads list.
 $data=New-Data downloads;$a=Start-Owned $data;$b=Start-Owned $data;$file=Join-Path $data native-downloads.v1
 function Saved{$t=if(Test-Path $file){[IO.File]::ReadAllText($file)}else{''};(@([regex]::Matches($t,'/(\w+)\.zip')|%{$_.Groups[1].Value}) -join ',')}
 Go $a '/one.zip';[void](Until {(Saved) -match 'one'});Go $b '/two.zip';[void](Until {(Saved) -match 'two'});$both=Saved
 Check 'a download in one window does not erase the other window''s record' ($both -eq 'one,two') $both
 Cmd $a 'downloads-clear';Go $b '/three.zip';[void](Until {(Saved) -match 'three'});$after=Saved
 Check 'downloads cleared in one window do not come back from the other' ($after -eq 'three') $after
 Stop-Owned $b;Stop-Owned $a

 # 5. Closing other tabs wakes none of them.
 $data=New-Data tabs;$o=Start-Owned $data;Go $o '/a';[void](Until {(Title $o) -like '*page a*'})
 foreach($n in 'b','c','d'){Cmd $o "page-tab:$base/$n";[void](Until {(Hits "/$n") -ge 1})};Start-Sleep -Milliseconds 800
 Stop-Owned $o;$o=Start-Owned $data;[void](Until {(Tabs $o).Count -ge 4});$t=Tabs $o;$asleep=@($t|?{(Field $_ 'deferred') -eq 'true'}).Count
 $first=(Hits '/b'),(Hits '/c');Cmd $o 'close-others:3';[void](Until {(Title $o) -like '*page d*'});Start-Sleep -Milliseconds 1200;$then=(Hits '/b'),(Hits '/c');$t=Tabs $o
 Check 'closing the other tabs does not load them on the way' ($asleep -eq 3 -and $t.Count -eq 1 -and "$first" -eq "$then") "unloaded=$asleep; tabs=$($t.Count); requests for b,c before=$first after=$then"
 Stop-Owned $o

 # 6. Full screen ends with the tab that asked for it.
 $o=Start-Owned (New-Data screen);$h=$o.p.MainWindowHandle;Go $o '/a';[void](Until {(Title $o) -like '*page a*'});Cmd $o "page-tab:$base/fs";Cmd $o 'select:1';[void](Until {(Title $o) -like '*FS idle*'});Start-Sleep -Milliseconds 500
 $rect=New-Object SweepWin+RECT;[void][SweepWin]::GetWindowRect($h,[ref]$rect);$front=Front $o
 $c=Click $o ([int](($rect.L+$rect.R)/2)) ([int](($rect.T+$rect.B)/2+60));$on=Until {(State $o native-fullscreen-state.txt) -like 'fullscreen=true;page=true*'} 6
 Cmd $o 'select:0';$off=Until {(State $o native-fullscreen-state.txt) -like 'fullscreen=false;page=false*'} 4
 Check 'switching tabs ends a page''s full screen' ($on -and $off) "$c; foreground=$front; entered=$on; $((State $o native-fullscreen-state.txt).Trim())"
 if(!$off){Cmd $o 'exit-fullscreen'};Cmd $o 'select:1';Go $o '/fs';[void](Until {(Title $o) -like '*FS idle*'});Start-Sleep -Milliseconds 500;[void](Front $o)
 $c=Click $o ([int](($rect.L+$rect.R)/2)) ([int](($rect.T+$rect.B)/2+60));$on=Until {(State $o native-fullscreen-state.txt) -like 'fullscreen=true;page=true*'} 6
 Cmd $o 'close:1';$off=Until {(State $o native-fullscreen-state.txt) -like 'fullscreen=false;page=false*'} 4
 Check 'closing the tab ends its full screen' ($on -and $off) "$c; entered=$on; $((State $o native-fullscreen-state.txt).Trim())"
 if(!$off){Cmd $o 'exit-fullscreen'}

 # 7. The moon button closes its own panel (its place is the shield's, one button to the right).
 [void](Front $o);$s=(Field (State $o native-chrome-state.txt) 'shield') -split ','|%{[int]$_};$pt=New-Object SweepWin+POINT;$pt.X=[int](($s[0]+$s[2])/2)+($s[2]-$s[0]);$pt.Y=[int](($s[1]+$s[3])/2);[void][SweepWin]::ClientToScreen($h,[ref]$pt)
 $c=Click $o $pt.X $pt.Y;$open=Until {(State $o native-popup-state.txt) -like 'open=true;kind=dark*'} 4;Start-Sleep -Milliseconds 300
 $c2=Click $o $pt.X $pt.Y;Start-Sleep -Milliseconds 700;$left=(State $o native-popup-state.txt) -split "`n"|Select-Object -First 1
 Check 'a second click on the moon button closes its panel' ($open -and $c2 -eq 'clicked' -and $left -like 'open=false*') "$c; opened=$open; second $c2; $left"
 Cmd $o 'popup:close'

 # 8. AltGr arrives as Ctrl+Alt: AltGr+T types a letter on many keyboards, never Ctrl+T. Plain Ctrl+T still opens a tab.
 $n=(Tabs $o).Count;[void](Front $o);$sent=[SweepWin]::Chord($h,[byte[]](0x11,0x12,0x54));Start-Sleep -Milliseconds 900;$alt=(Tabs $o).Count
 [void](Front $o);$sent2=[SweepWin]::Chord($h,[byte[]](0x11,0x54));[void](Until {(Tabs $o).Count -gt $alt} 4);$plain=(Tabs $o).Count
 Check 'AltGr and a letter is typing, not a browser shortcut' ($sent -and $sent2 -and $alt -eq $n -and $plain -eq $n+1) "sent=$sent,$sent2; tabs $n, after AltGr+T $alt, after Ctrl+T $plain"
 Stop-Owned $o
 # 10. The Settings page shows what is saved, also when it was changed elsewhere, and a switch saves only itself.
 $o=Start-Owned (New-Data settings);$h=$o.p.MainWindowHandle;function Dark{((State $o native-dark-state.txt) -split "`n")[0]};Go $o '/a';[void](Until {(Title $o) -like '*page a*'});Cmd $o 'settings'
 [void](Until {[SweepWin]::Control($h,116) -ne 0});$before=Field (Dark) 'mode';$shown0=[int][SweepWin]::SendMessageW([SweepWin]::Control($h,116),0x147,0,0)
 [void](Front $o);$sent=[SweepWin]::Chord($h,[byte[]](0x11,0x10,0x44));[void](Until {(Field (Dark) 'mode') -ne $before} 5);$changed=Field (Dark) 'mode';$shown=[int][SweepWin]::SendMessageW([SweepWin]::Control($h,116),0x147,0,0)
 [void](Front $o);[void][SweepWin]::SendMessageW([SweepWin]::Control($h,105),0xF5,0,0);Start-Sleep -Milliseconds 500;$after=Field (Dark) 'mode'
 Check 'a switch on the Settings page keeps a choice made elsewhere' ($sent -and $changed -ne $before -and $shown -ne $shown0 -and $after -eq $changed) "website mode $before, Ctrl+Shift+D $changed (page showed item $shown0 then $shown), after another switch $after"

 # 11. Fast clicks on the find bar are all clicks, none a double click that nothing handles.
 Go $o '/a';Cmd $o "page-tab:$base/a";Cmd $o 'select:0';Cmd $o 'find-bar:open';$bar=[IntPtr]::Zero;[void](Until {$script:bar=[SweepWin]::Top($o.p.Id,'RaijinFindBar');$script:bar -ne 0} 5)
 Check 'fast clicks in the find bar all count' ($bar -ne 0 -and ([SweepWin]::GetClassLongW($bar,-26) -band 8) -eq 0) "bar=$bar; class style=$(if($bar -ne 0){[SweepWin]::GetClassLongW($bar,-26)})"
 Stop-Owned $o

 # 12. The page is told when the window moves (its drop-downs and tooltips are placed from there).
 $o=Start-Owned (New-Data place);$h=$o.p.MainWindowHandle;Go $o '/place';[void](Until {(Title $o) -match 'at -?\d+ -?\d+'});$was=if((Title $o) -match 'at (-?\d+) '){[int]$matches[1]};[void][SweepWin]::GetWindowRect($h,[ref]$rect)
 [void][SweepWin]::SetWindowPos($h,[IntPtr]::Zero,$rect.L+90,$rect.T+40,0,0,0x15);[void](Until {(Title $o) -match 'at (-?\d+) ' -and [int]$matches[1] -ne $was} 4);$now=if((Title $o) -match 'at (-?\d+) '){[int]$matches[1]}
 Check 'a page knows its place after the window moved' ($now -ne $was) "left edge $was, then $now"

 # 13. Typing goes to a pop-up window's page as soon as it opens.
 Go $o '/opener';[void](Until {(Title $o) -like '*opener*'});Start-Sleep -Milliseconds 500;[void][SweepWin]::GetWindowRect($h,[ref]$rect);[void](Front $o);$c=Click $o ([int](($rect.L+$rect.R)/2)) ([int](($rect.T+$rect.B)/2+60))
 $opened=Until {(Hits '/popup') -ge 1} 8;$focused=Until {(Hits '/popup-focus') -ge 1} 5
 Check 'a pop-up window''s page has the keyboard when it opens' ($opened -and $focused) "$c; opened=$opened; focused=$focused"
 Stop-Owned $o

 # 9. A window that had to wait for another starting one opens itself; it does not quit and start a second copy. The test holds the program
 # folder's start lock (update_swap::lock) for a moment, as a window starting at the same time does.
 $folder='\\?\'+(Get-Item (Split-Path ([IO.Path]::GetFullPath($NativeExe)))).FullName;$hash=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($folder.ToUpperInvariant()))).Replace('-','').ToLower().Substring(0,20)
 $held=New-Object Threading.Mutex($false,"Global\Raijin.Update.$hash");[void]$held.WaitOne(10000);$d=New-Data wait;$p=$null
 try{$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$d+'"'),'--test-open-file') -PassThru;Start-Sleep -Milliseconds 1500;$p.Refresh();$waited=!$p.HasExited -and $p.MainWindowHandle -eq 0}finally{$held.ReleaseMutex();$held.Dispose()}
 [void](Until {$p.Refresh();$p.HasExited -or $p.MainWindowHandle -ne 0} 15);$quit=$p.HasExited
 if($quit){Start-Sleep 2;foreach($q in @(Get-CimInstance Win32_Process -Filter "Name='RaijinNative.exe'"|?{$_.CommandLine -like "*$d*"})){$p=Get-Process -Id $q.ProcessId}};$x=@{p=$p;data=$d};$running.Add($x);Stop-Owned $x
 Check 'a window that waited for another start opens without starting twice' ($waited -and !$quit) "waited=$waited; quit and started again=$quit"
}catch{$failure="$($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)"}finally{
 [void][SweepWin]::SetCursorPos($cursor.X,$cursor.Y);foreach($o in @($running)){try{Stop-Owned $o}catch{};if(!$o.p.HasExited){foreach($i in (Tree $o.p.Id)|Sort-Object -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}}}
 if($server){Stop-Job $server;Remove-Job $server -Force}
 if(!$failure -and $checks.Count -ne 16){$failure='did not complete'}elseif(!$failure -and @($checks|?{!$_.success}).Count){$failure='check failed'}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output;if($failure){Write-Host "FAILURE $failure"}}
