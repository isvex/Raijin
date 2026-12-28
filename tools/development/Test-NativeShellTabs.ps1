[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native tab order, pinning, drag reorder, close-others and vertical sidebar scrolling (0.9.35+), in owned data folders.
# Drag and wheel are mouse messages posted to the owned test window only (no keystrokes, no foreground needed).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeTabsWin' -as [type])){Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class NativeTabsWin {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr w,StringBuilder b,uint flags,uint timeout,out IntPtr result);
 static string Class(IntPtr h){var b=new StringBuilder(128);GetClassNameW(h,b,b.Capacity);return b.ToString();}
 static string Text(IntPtr h){var b=new StringBuilder(2048);IntPtr r;SendMessageTimeoutW(h,13,(IntPtr)b.Capacity,b,2,300,out r);return b.ToString();}
 public static string Dialogs(int pid){var text=new List<string>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&Class(h)=="#32770"){text.Add(Text(h));EnumChildWindows(h,(c,v)=>{if(Class(c)=="Static")text.Add(Text(c));return true;},IntPtr.Zero);}return true;},IntPtr.Zero);return string.Join(" | ",text);}

 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Start-Owned($vertical){
 $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-tabs-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
 if($vertical){[IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=true`n")}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 $p.Refresh();$owner=0;[void][NativeTabsWin]::GetWindowThreadProcessId($p.MainWindowHandle,[ref]$owner)
 if($p.MainWindowHandle -eq 0 -or $owner -ne $p.Id){throw 'Owned test window not found.'}
 @{p=$p;data=$data;h=$p.MainWindowHandle}
}
# The browser deletes the command file when it takes the command; a busy UI thread (many new tabs) can take seconds.
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){$diag=[NativeTabsWin]::Dialogs($o.p.Id);[IO.File]::WriteAllText((Join-Path (Split-Path $Output) "timeout-dialogs.txt"),$diag);$null=Shot $o "tabs-command-timeout";throw "Command not taken: $v; owned dialogs: $diag"};Start-Sleep -Milliseconds 400}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{$m=@{};foreach($pair in $_ -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]@{id=$m.id;pinned=$m.pinned -eq 'true';active=$m.active -eq 'true'}})}
function Prefs($o){Cmd $o 'state';$m=@{};foreach($pair in ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim() -split ';')){$k,$v=$pair -split '=',2;$m[$k]=$v};$m}
function Ids($o){(Tabs $o|%{$_.id}) -join ','}
function Post($o,$msg,$w,$x,$y){[void][NativeTabsWin]::PostMessageW($o.h,$msg,[IntPtr]$w,[IntPtr](($y -shl 16) -bor ($x -band 0xFFFF)));Start-Sleep -Milliseconds 120}
function Shot($o,$name){$r=New-Object NativeTabsWin+RECT;[void][NativeTabsWin]::GetWindowRect($o.h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativeTabsWin]::PrintWindow($o.h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
$o=$null
try{
 # Horizontal strip: pin, group-bounded moves, unpin, drag, close-others.
 $o=Start-Owned $false
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),"about:blank`nabout:blank`nabout:blank`nabout:blank`n");Start-Sleep 3
 $start=@(Tabs $o);Check 'five tabs open' ($start.Count -eq 5) (Ids $o)
 $ids=$start.id
 Cmd $o 'pin:3';$t=@(Tabs $o)
 Check 'pinning moves the tab to the front and marks it pinned' ($t[0].id -eq $ids[3] -and $t[0].pinned -and @($t|?{$_.pinned}).Count -eq 1) (Ids $o)
 Cmd $o 'move-tab:4,0';$t=@(Tabs $o)
 Check 'an unpinned tab cannot move into the pinned group' ($t[0].id -eq $ids[3] -and $t[1].id -eq $ids[4]) (Ids $o)
 Cmd $o 'move-tab:0,4';$t=@(Tabs $o)
 Check 'a pinned tab stays within the pinned group' ($t[0].id -eq $ids[3]) (Ids $o)
 $o.shotPinned=Shot $o 'tabs-horizontal-pinned';$shots+=$o.shotPinned
 Cmd $o 'unpin:0';$t=@(Tabs $o)
 Check 'unpinning keeps the tab first among unpinned tabs' ($t[0].id -eq $ids[3] -and !($t|?{$_.pinned})) (Ids $o)
 # Drag: 5 tabs share the strip at 184 px each (100% scale), starting after the scrollable "+ Space" button; press tab 1, release over tab 3.
 $before=@(Tabs $o).id;Post $o 0x0201 1 480 23;Post $o 0x0200 1 505 23;Post $o 0x0200 1 700 23;Post $o 0x0200 1 860 23;Post $o 0x0202 0 860 23;Start-Sleep -Milliseconds 400
 $t=@(Tabs $o)
 Check 'dragging a tab reorders it and it stays selected' ($t[3].id -eq $before[1] -and $t[3].active -and $t[1].id -eq $before[2]) ("before=$($before -join ',') after=$(Ids $o)")
 Cmd $o 'pin:4';$keep=@(Tabs $o)[2].id;Cmd $o 'close-others:2';$t=@(Tabs $o)
 Check 'close other tabs keeps pinned tabs and the chosen tab' ($t.Count -eq 2 -and $t[0].pinned -and $t[1].id -eq $keep -and $t[1].active) (Ids $o)
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);$o=$null

 # Vertical sidebar: overflow scrolls, follows the selection, and the wheel scrolls it.
 $o=Start-Owned $true
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),((1..39|%{'about:blank'}) -join "`n")+"`n");Start-Sleep 8
 $t=@(Tabs $o);$s=Prefs $o
 Check 'forty tabs open in the sidebar' ($t.Count -eq 40 -and $s.verticalTabs -eq 'true') "tabs=$($t.Count)"
 Check 'opening tabs past the window scrolls the sidebar to the new tab' ([int]$s.tabScroll -gt 0) "tabScroll=$($s.tabScroll)"
 $o.shotEnd=Shot $o 'tabs-vertical-scrolled';$shots+=$o.shotEnd
 Cmd $o 'select:0';$s=Prefs $o
 Check 'selecting the first tab scrolls it into view' ($s.tabScroll -eq '0') "tabScroll=$($s.tabScroll)"
 $pt=New-Object NativeTabsWin+POINT;$pt.X=30;$pt.Y=300;[void][NativeTabsWin]::ClientToScreen($o.h,[ref]$pt)
 Post $o 0x020A ((-120 -band 0xFFFF) -shl 16) $pt.X $pt.Y;Start-Sleep -Milliseconds 300;$s=Prefs $o
 Check 'the wheel over the sidebar scrolls the tabs' ([int]$s.tabScroll -gt 0) "tabScroll=$($s.tabScroll)"
 Cmd $o 'scroll-tabs:1000000';$s=Prefs $o;$max=[int]$s.tabScroll
 Cmd $o 'scroll-tabs:1000';$s=Prefs $o
 Check 'sidebar scroll is clamped to its content' ($max -gt 0 -and [int]$s.tabScroll -eq $max) "max=$max now=$($s.tabScroll)"
 $o.shotBottom=Shot $o 'tabs-vertical-bottom';$shots+=$o.shotBottom
 Check 'vertical tabs open as the compact rail by default' ([int](Prefs $o).contentLeft -lt 100) "contentLeft=$((Prefs $o).contentLeft)"
 # The strip is the vertical tabs (owner, 2026-12-09): no panel opens over the page; a resting pointer shows the tab's name beside the strip.
 Cmd $o 'scroll-tabs:-1000000';Cmd $o 'hover-at:30:182';Start-Sleep -Milliseconds 300;Cmd $o 'strip-tip';$tip=Get-Content (Join-Path $o.data native-strip-tip-state.txt) -Raw;$s=Prefs $o
 Check 'hovering a tab in the strip names it beside the strip, and nothing opens over the page' ($tip -match 'stripTip=true;text=\S' -and [int]$s.contentLeft -lt 100) "tip=$($tip.Trim()) contentLeft=$($s.contentLeft)"
 Cmd $o 'hover-at:500:400';Start-Sleep -Milliseconds 300;Cmd $o 'strip-tip';$tip=Get-Content (Join-Path $o.data native-strip-tip-state.txt) -Raw
 Check 'moving off the strip hides the name' ($tip -match 'stripTip=false') "tip=$($tip.Trim())"
 Cmd $o 'slim-sidebar:0';Start-Sleep -Milliseconds 300 # the full-width sidebar (Settings > Compact vertical tabs off) resizes
 # Sidebar resize: drag its right edge (mouse messages to the owned window), clamp, double-click reset; saved with preferences.
 $left=[int](Prefs $o).contentLeft;Post $o 0x0201 1 ($left-3) 300;Post $o 0x0200 1 230 300;Post $o 0x0200 1 200 300;Post $o 0x0202 0 200 300;Start-Sleep -Milliseconds 400
 $s=Prefs $o;$saved=Get-Content (Join-Path $o.data native-preferences.v1) -Raw
 Check 'dragging the sidebar edge resizes it and saves the width' ($left -eq 254 -and $s.contentLeft -eq '202' -and $s.sidebarWidth -eq '200' -and $saved -match "sidebarWidth=200`n") "from=$left to=$($s.contentLeft) saved=$($saved -match 'sidebarWidth=200')"
 Post $o 0x0201 1 197 300;Post $o 0x0200 1 40 300;Post $o 0x0202 0 40 300;Start-Sleep -Milliseconds 400;$s=Prefs $o
 Check 'the sidebar width stays within 180 to 252' ($s.contentLeft -eq '182') "contentLeft=$($s.contentLeft)"
 Post $o 0x0203 1 177 300;Start-Sleep -Milliseconds 400;$s=Prefs $o
 Check 'double-clicking the sidebar edge restores the full width' ($s.contentLeft -eq '254' -and (Get-Content (Join-Path $o.data native-preferences.v1) -Raw) -match "sidebarWidth=252`n") "contentLeft=$($s.contentLeft)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned windows and data only: fixture command channel plus mouse messages posted to the verified owned window (drag, wheel). Context menu and real pointer input are not driven. Assumes 100% display scale for drag coordinates.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
