[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native page tools and main menu (0.9.41+): zoom (bounded, per tab, saved with the session), mute, keep-awake, reopen
# closed tab, screenshot (owned path; refused inside the profile), find/print/developer tools start, menu contents and
# layout commands. Owned data folders and a loopback page server; directed clicks and fixture commands.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeToolsWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativeToolsWin {
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p,IntPtr after,string cls,string title);
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@();$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-tools-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$p.Refresh();$o.h=$p.MainWindowHandle;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText(($f+'.tmp'),$v);Move-Item -LiteralPath ($f+'.tmp') -Destination $f -Force;for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Tools($o){Cmd $o 'state';$l=Get-Content (Join-Path $o.data native-tools-state.txt);@{head=(Parse $l[0]);items=@($l|?{$_ -match '^item='}|%{Parse $_})}}
function Wait-ScreenshotTrace($o,$expected){
 $limit=(Get-Date).AddSeconds(10)
 do{$trace=(Tools $o).head;if($trace.screenshot -like $expected){break};Start-Sleep -Milliseconds 150}while((Get-Date) -lt $limit)
 $trace
}
function Prefs($o){Cmd $o 'state';Parse ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim())}
function Chrome($o){Cmd $o state;Parse (Get-Content (Join-Path $o.data native-chrome-state.txt) -First 1)}
function Check-WebEdge($o,$name){
 Cmd $o state
 $line=Get-Content (Join-Path $o.data native-tools-state.txt) | Where-Object {$_ -match '^webRight='}
 $edge=if($line){Parse $line}
 Check $name ($edge -and [int]$edge.clientRight -gt 0 -and [int]$edge.border -gt 0 -and [int]$edge.webRight -eq ([int]$edge.clientRight - [int]$edge.border)) $line
}
function Owned-ZoomPanel($o){
 $menu=[IntPtr]::Zero
 while(($menu=[NativeToolsWin]::FindWindowExW([IntPtr]::Zero,$menu,'RaijinPopup','Page zoom')) -ne 0){
  [uint32]$pidOfMenu=0
  [void][NativeToolsWin]::GetWindowThreadProcessId($menu,[ref]$pidOfMenu)
  if($pidOfMenu -eq $o.p.Id){return $menu}
 }
}
function Click-Owned($window,$x,$y){
 $point=[IntPtr](($y -shl 16) -bor ($x -band 65535))
 [void][NativeToolsWin]::SendMessageW($window,0x201,[IntPtr]1,$point)
 [void][NativeToolsWin]::SendMessageW($window,0x202,[IntPtr]::Zero,$point)
}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Shot($o,$name){$r=New-Object NativeToolsWin+RECT;[void][NativeToolsWin]::GetWindowRect($o.h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativeToolsWin]::PrintWindow($o.h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Tools $path</title><body style='background:#fff'><h1>Page $path</h1><p>Find me: needle.</p>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$shotDir=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-tools-shots-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($shotDir)
try{
 $base="http://127.0.0.1:$port"
 $data=New-Data;$o=Start-Owned $data
 Cmd $o "navigate-active:$base/a";[IO.File]::WriteAllText((Join-Path $data open.txt),"$base/b`n$base/c`n");Start-Sleep 4;Cmd $o 'select:0';Start-Sleep 1
 Check-WebEdge $o 'the web viewport reaches the right frame line with horizontal tabs'
 # Zoom: 10% steps, bounded, per tab.
 Cmd $o 'zoom:in';Cmd $o 'zoom:in';$t=Tabs $o;$z1=$t[0].zoom
 Cmd $o 'zoom:out';$t=Tabs $o;$z2=$t[0].zoom
 Check 'zoom steps by 10% on the selected tab only' ($z1 -eq '120' -and $z2 -eq '110' -and $t[1].zoom -eq '100') "after two in=$z1 one out=$z2 other=$($t[1].zoom)"
 $chrome=Chrome $o;$address=@($chrome.address -split ','|ForEach-Object {[int]$_});$zoom=@($chrome.zoom -split ','|ForEach-Object {[int]$_})
 $edit=[NativeToolsWin+RECT]::new();$origin=[NativeToolsWin+POINT]::new()
 [void][NativeToolsWin]::GetWindowRect([NativeToolsWin]::GetDlgItem($o.h,1),[ref]$edit)
 [void][NativeToolsWin]::ClientToScreen($o.h,[ref]$origin)
 Check 'nondefault zoom has its own rectangle after the actual URL edit control' ($zoom[2] -gt $zoom[0] -and $address[2] -le $zoom[0] -and $edit.Rt - $origin.X -lt $zoom[0]) "address=$($chrome.address) zoom=$($chrome.zoom)"
 [uint32]$owner=0;[void][NativeToolsWin]::GetWindowThreadProcessId($o.h,[ref]$owner)
 Check 'the zoom test is targeting its own browser window' ($owner -eq $o.p.Id) 'owned HWND'
 $x=[int](($zoom[0]+$zoom[2])/2);$y=[int](($zoom[1]+$zoom[3])/2)
 Click-Owned $o.h $x $y
 for($i=0;$i -lt 30 -and !(Owned-ZoomPanel $o);$i++){Start-Sleep -Milliseconds 100}
 $panel=Owned-ZoomPanel $o
 Check 'clicking the URL-side zoom badge opens native zoom controls' ([bool]$panel) 'owned Page zoom panel'
 Cmd $o 'state'
 $panelState=Get-Content (Join-Path $o.data native-popup-state.txt)
 $size=Parse $panelState[1]
 $controls=@($panelState | Where-Object {$_ -match '^row='} | ForEach-Object {
  ,@((Parse $_).rect -split ',' | ForEach-Object {[int]$_})
 })
 Check 'zoom controls fit in one horizontal row' ($controls.Count -eq 3 -and $controls[0][1] -eq $controls[1][1] -and $controls[1][1] -eq $controls[2][1] -and $controls[0][2] -lt $controls[1][0] -and $controls[1][2] -lt $controls[2][0] -and [int]$size.height/[double]$size.scale -lt 110) $panelState[1]
 $shots+=Shot @{h=$panel} 'zoom-panel'
 foreach($step in @(@(1,120),@(0,110),@(0,100),@(1,110))){
  $r=$controls[$step[0]];Click-Owned $panel ([int](($r[0]+$r[2])/2)) ([int](($r[1]+$r[3])/2))
  Cmd $o 'state'
  $expected=$step[1]
  Check "zoom panel stays open and shows ${expected}% after a step" ((Owned-ZoomPanel $o) -eq $panel -and (Get-Content (Join-Path $o.data native-popup-state.txt)) -contains "zoom=$expected") "button=$($step[0])"
 }
 $r=$controls[2];Click-Owned $panel ([int](($r[0]+$r[2])/2)) ([int](($r[1]+$r[3])/2))
 Check 'Reset closes the panel and restores 100%' ((Tabs $o)[0].zoom -eq '100' -and !(Owned-ZoomPanel $o)) 'owned Reset control'
 Cmd $o 'zoom:in'; Click-Owned $o.h $x $y
 for($i=0;$i -lt 30 -and !(Owned-ZoomPanel $o);$i++){Start-Sleep -Milliseconds 100}
 Check 'the zoom panel reopens before switching tabs' ([bool](Owned-ZoomPanel $o)) 'owned Page zoom panel'
 Cmd $o 'select:1';Check 'switching to a default-zoom tab removes the badge' ((Chrome $o).zoom -eq '0,0,0,0') 'no zoom rectangle'
 Check 'switching tabs dismisses the old zoom panel' (!(Owned-ZoomPanel $o)) 'no owned Page zoom panel'
 Cmd $o 'select:0';Check 'switching back restores the zoom badge' ((Chrome $o).zoom -ne '0,0,0,0') 'tab-specific zoom rectangle'
 Click-Owned $o.h $x $y
 Check 'the badge reopens its panel on the original tab' ([bool](Owned-ZoomPanel $o)) 'owned Page zoom panel'
 Click-Owned $o.h $x $y
 Check 'clicking the zoom badge again dismisses its panel' (!(Owned-ZoomPanel $o)) 'no owned Page zoom panel'
 1..25|%{Cmd $o 'zoom:in'};$hi=(Tabs $o)[0].zoom;Cmd $o 'zoom:reset';$reset=(Tabs $o)[0].zoom;1..10|%{Cmd $o 'zoom:out'};$lo=(Tabs $o)[0].zoom
 Check 'zoom stays within 30% to 300% and resets to 100%' ($hi -eq '300' -and $reset -eq '100' -and $lo -eq '30') "max=$hi reset=$reset min=$lo"
 Cmd $o 'zoom:reset';1..5|%{Cmd $o 'zoom:in'}
 # Mute and keep awake.
 Cmd $o 'mute:1';$t=Tabs $o;Cmd $o 'awake:2';$t2=Tabs $o
 Check 'mute toggles the tab''s audio' ($t[1].muted -eq 'true' -and $t[0].muted -eq 'false') "muted=$($t[1].muted)"
 Check 'a kept-awake tab is never eligible to sleep' ($t2[2].awake -eq 'true' -and $t2[2].eligible -eq 'false') "awake=$($t2[2].awake) eligible=$($t2[2].eligible)"
 # Screenshot: saved to an owned path as a valid PNG, refused inside the browser profile.
 $png=Join-Path $shotDir 'page.png';Cmd $o "screenshot-to:$png";$tr=Wait-ScreenshotTrace $o 'saved:*'
 $bytes=if(Test-Path $png){[IO.File]::ReadAllBytes($png)}else{@()}
 Check 'a page screenshot is saved as a PNG' ($tr.screenshot -like 'saved:*' -and $bytes.Count -gt 1000 -and $bytes[1] -eq 80 -and $bytes[2] -eq 78) "trace=$($tr.screenshot) bytes=$($bytes.Count)"
 Cmd $o "screenshot-to:$(Join-Path $data 'inside.png')";$tr=Wait-ScreenshotTrace $o 'refused:*'
 Check 'a screenshot is never written inside the browser profile' ($tr.screenshot -like 'refused:*' -and !(Test-Path (Join-Path $data 'inside.png'))) $tr.screenshot
 # Find, print and developer tools start through the engine.
 Cmd $o 'menu-command:12';Start-Sleep 1;Cmd $o 'menu-command:15';Start-Sleep 3;$tr=(Tools $o).head
 $tree=Tree $o.p.Id;$dev=@(Get-Process -Id $tree -ErrorAction SilentlyContinue|?{$_.MainWindowTitle -like 'DevTools*'})
 Check 'find on page starts the engine find bar' ($tr.find -eq 'Some(0)') "find=$($tr.find)"
 Check 'developer tools open in their own window' ($tr.devtools -eq 'Some(0)' -and $dev.Count -ge 1) "hr=$($tr.devtools) windows=$($dev.Count)"
 foreach($d in $dev){[void]$d.CloseMainWindow()}
 # Reopen closed tab: address, zoom and keep-awake come back.
 Cmd $o 'close:2';$before=(Tools $o).head.closed;Cmd $o 'reopen';Start-Sleep 3;$t=Tabs $o;$after=(Tools $o).head.closed
 $re=$t|?{$_.active -eq 'true'}
 Check 'reopen closed tab brings back the page with its keep-awake choice' ($before -eq '1' -and $after -eq '0' -and $t.Count -eq 3 -and $re.awake -eq 'true') "closed $before -> $after tabs=$($t.Count) awake=$($re.awake)"
 # Menu contents follow state.
 $items=(Tools $o).items
 Check 'the main menu lists the page tools with current state' ($items.Count -eq 31 -and ($items|?{$_.item -eq '28'}).enabled -eq 'false' -and ($items|?{$_.item -eq '33'}).enabled -eq 'true' -and ($items|?{$_.item -eq '4'}).enabled -eq 'false' -and ($items|?{$_.label -eq 'Find on page'}).enabled -eq 'true' -and ($items|?{$_.item -eq '8'}).enabled -eq 'false' -and !($items|?{$_.item -in '39','70','71'})) (($items|%{"$($_.item):$($_.enabled):$($_.checked)"}) -join ' ')
 $o.shot=Shot $o 'tools-horizontal';$shots+=$o.shot
 # Layout from the menu: vertical tabs, then hide and show the sidebar (saved, preferences format 8).
 Cmd $o 'menu-command:7';$p1=Prefs $o;Cmd $o 'menu-command:8';$p2=Prefs $o;$saved=Get-Content (Join-Path $data native-preferences.v1) -Raw
 Check 'the menu switches to vertical tabs (the compact rail by default)' ($p1.verticalTabs -eq 'true' -and $p1.contentLeft -eq '62') "vertical=$($p1.verticalTabs) left=$($p1.contentLeft)"
 Check 'hiding the sidebar retains the content-card margin and is saved' ($p2.sidebarVisible -eq 'false' -and $p2.contentLeft -eq '12' -and $saved -match "^RaijinNativePreferences=16`n" -and $saved -match "sidebarVisible=false`n") "visible=$($p2.sidebarVisible) left=$($p2.contentLeft)"
 $o.shotHidden=Shot $o 'tools-sidebar-hidden';$shots+=$o.shotHidden
 Cmd $o 'menu-command:8';$p3=Prefs $o
 Check 'showing the sidebar restores it (the compact rail)' ($p3.sidebarVisible -eq 'true' -and $p3.contentLeft -eq '62') "left=$($p3.contentLeft)"
 Check-WebEdge $o 'the web viewport reaches the right frame line with vertical tabs'
 # Zoom and keep-awake are saved with the session.
 Cmd $o 'select:0';$z=(Tabs $o)[0].zoom;Stop-Owned $o
 $session=[IO.File]::ReadAllText((Join-Path $data native-session.v1))
 $o=Start-Owned $data;Cmd $o 'select:0';Start-Sleep 3;$t=Tabs $o
 Check 'zoom and keep-awake come back with the session' ($session -match '^RaijinNativeSession=[34]\r?\n' -and $z -eq '150' -and $t[0].zoom -eq '150' -and @($t|?{$_.awake -eq 'true'}).Count -eq 1) "saved=$z restored=$($t[0].zoom) awake=$(@($t|?{$_.awake -eq 'true'}).Count)"
 Stop-Owned $o
 # Print last, in its own window: a print dialog pending in a background test window holds up new pages (see record).
 $o=Start-Owned (New-Data);Cmd $o "navigate-active:$base/p";Start-Sleep 3;Cmd $o 'menu-command:13';Start-Sleep 2;$tr=(Tools $o).head
 Check 'print opens Raijin''s print panel' ($tr.print -eq 'Some(0)') "print=$($tr.print)"
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned windows/data and a loopback server. Directed zoom panel clicks and fixture commands. Keyboard shortcuts, the main menu, Save As and find/print UI contents are outside this test. DevTools windows found in the owned process tree were closed.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
