[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native spaces (0.9.40+): create, move, collapse, drag into a space, the name/colour dialog, remove, and saving with the session, in owned data folders.
# Clicks and drags are mouse messages posted to the verified owned window; the dialog is driven with WM_SETTEXT/BM_CLICK on its own controls (no keystrokes).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeSpacesWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativeSpacesWin {
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Start-Owned($vertical,$data){
 if(!$data){$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-spaces-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
  [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=$(([string]$vertical).ToLower())`n")}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 $p.Refresh();$owner=0;[void][NativeSpacesWin]::GetWindowThreadProcessId($p.MainWindowHandle,[ref]$owner)
 if($p.MainWindowHandle -eq 0 -or $owner -ne $p.Id){throw 'Owned test window not found.'}
 @{p=$p;data=$data;h=$p.MainWindowHandle}
}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function State($o){Cmd $o 'state';$lines=Get-Content (Join-Path $o.data native-state.txt);@{tabs=@($lines|?{$_ -match '^tab='}|%{Parse $_});spaces=@($lines|?{$_ -match '^space='}|%{Parse $_})}}
function Xy($at){$x,$y=$at -split ',';@([int]$x,[int]$y)}
function Post($o,$msg,$w,$x,$y){[void][NativeSpacesWin]::PostMessageW($o.h,$msg,[IntPtr]$w,[IntPtr](($y -shl 16) -bor ($x -band 0xFFFF)));Start-Sleep -Milliseconds 120}
# Fixed-width WPF top tabs can scroll; never click coordinates captured before scrolling/selection.
function Strip-Start($o){Cmd $o state;$path=Join-Path $o.data native-chrome-state.txt;if(!(Test-Path $path)){return};for($i=0;$i -lt 20;$i++){$h=Parse (Get-Content $path -First 1);if($h.vertical -eq 'true' -or [int]$h.offset -eq 0){return};$r=@($h.left -split ','|ForEach-Object {[int]$_});$x=[int](($r[0]+$r[2])/2);$y=[int](($r[1]+$r[3])/2);Post $o 0x0201 1 $x $y;Post $o 0x0202 0 $x $y;Cmd $o state};throw 'Top strip did not reach its start.'}
function Shot($o,$name){$r=New-Object NativeSpacesWin+RECT;[void][NativeSpacesWin]::GetWindowRect($o.h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativeSpacesWin]::PrintWindow($o.h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
# The space dialog, verified to belong to the owned browser process.
function Dialog($o,$title){for($i=0;$i -lt 40;$i++){$d=[NativeSpacesWin]::FindWindowW('#32770',$title);if($d -ne 0){$pid2=0;[void][NativeSpacesWin]::GetWindowThreadProcessId($d,[ref]$pid2);if($pid2 -eq $o.p.Id){return $d}};Start-Sleep -Milliseconds 150};throw "Owned dialog '$title' not found."}
function Click($d,$id){[void][NativeSpacesWin]::SendMessageW([NativeSpacesWin]::GetDlgItem($d,$id),0x00F5,[IntPtr]::Zero,$null);Start-Sleep -Milliseconds 200} # BM_CLICK
function Name($d,$text){[void][NativeSpacesWin]::SendMessageW([NativeSpacesWin]::GetDlgItem($d,401),0x000C,[IntPtr]::Zero,$text)} # WM_SETTEXT
$o=$null
try{
 # Horizontal strip.
 $o=Start-Owned $false
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),"about:blank`nabout:blank`nabout:blank`nabout:blank`n");Start-Sleep 3
 $s=State $o;$ids=$s.tabs.id;Check 'five tabs and no spaces' ($ids.Count -eq 5 -and $s.spaces.Count -eq 0) "tabs=$($ids.Count)"
 Cmd $o 'space-new:1:1:Work';$s=State $o
 Check 'a new space holds its tab, placed before tabs in no space' ($s.spaces.Count -eq 1 -and $s.spaces[0].name -eq 'Work' -and $s.spaces[0].color -eq 'Cyan' -and $s.tabs[0].id -eq $ids[1] -and $s.tabs[0].space -eq '0' -and $s.tabs[1].space -eq '-') (($s.tabs|%{"$($_.id):$($_.space)"}) -join ',')
 Cmd $o 'space-move:3:0';$s=State $o
 Check 'moving a tab into a space keeps the space together' ($s.tabs[1].id -eq $ids[3] -and $s.tabs[1].space -eq '0' -and $s.spaces[0].tabs -eq '2') (($s.tabs|%{"$($_.id):$($_.space)"}) -join ',')
 Cmd $o 'move-tab:3,0';$s=State $o
 Check 'a tab in no space cannot be moved into a space by reordering' ($s.tabs[0].space -eq '0' -and $s.tabs[1].space -eq '0' -and $s.tabs[2].space -eq '-') (($s.tabs|%{"$($_.id):$($_.space)"}) -join ',')
 $o.shotOpen=Shot $o 'spaces-horizontal';$shots+=$o.shotOpen
 Cmd $o 'select:4';Strip-Start $o;$s=State $o;$h=Xy $s.spaces[0].head;Post $o 0x0201 1 ($h[0]+10) ($h[1]+8);Post $o 0x0202 0 ($h[0]+10) ($h[1]+8);$s=State $o
 Check 'clicking a space header collapses it and hides its tabs' ($s.spaces[0].collapsed -eq 'true' -and $s.tabs[0].shown -eq 'False' -and $s.tabs[1].shown -eq 'False' -and $s.tabs[2].shown -eq 'True') (($s.tabs|%{"$($_.space):$($_.shown)"}) -join ',')
 $o.shotCollapsed=Shot $o 'spaces-horizontal-collapsed';$shots+=$o.shotCollapsed
 Cmd $o 'select:0';Strip-Start $o;$s=State $o
 Check 'selecting a tab opens its space' ($s.spaces[0].collapsed -eq 'false' -and $s.tabs[0].active -eq 'true' -and $s.tabs[0].shown -eq 'True') "collapsed=$($s.spaces[0].collapsed)"
 # Drag a tab in no space onto the space header: it joins the space.
 $moving=$s.tabs[3].id;$t=Xy $s.tabs[3].at;$h=Xy $s.spaces[0].head
 Post $o 0x0201 1 ($t[0]+40) ($t[1]+14);Post $o 0x0200 1 ($t[0]+20) ($t[1]+14);Post $o 0x0200 1 ($h[0]+12) ($h[1]+8);Post $o 0x0202 0 ($h[0]+12) ($h[1]+8);Start-Sleep -Milliseconds 300;$s=State $o
 $moved=$s.tabs|?{$_.id -eq $moving}
 Check 'dragging a tab onto a space header moves it into that space' ($moved.space -eq '0' -and $s.spaces[0].tabs -eq '3' -and $moved.active -eq 'true') (($s.tabs|%{"$($_.id):$($_.space)"}) -join ',')
 Cmd $o 'pin:0';$s=State $o
 Check 'pinning a tab takes it out of its space' ($s.tabs[0].pinned -eq 'true' -and $s.tabs[0].space -eq '-' -and $s.spaces[0].tabs -eq '2') (($s.tabs|%{"$($_.id):$($_.pinned):$($_.space)"}) -join ',')
 # The real dialog: an empty name is refused; a name and colour create the space with the tab.
 $last=$s.tabs.Count-1;$lastId=$s.tabs[$last].id
 Cmd $o "space-dialog:$last";$d=Dialog $o 'New Kumo'
 Name $d '   ';Click $d 1
 Check 'the space dialog refuses an empty name' ([NativeSpacesWin]::IsWindow($d)) 'dialog closed'
 Name $d 'Reading list';Click $d 413;Click $d 1;Start-Sleep -Milliseconds 400
 $s=State $o;$new=$s.spaces|?{$_.name -eq 'Reading list'}
 Check 'the dialog creates a named, coloured space holding the tab' (![NativeSpacesWin]::IsWindow($d) -and $new -and $new.color -eq 'Lavender' -and ($s.tabs|?{$_.id -eq $lastId}).space -eq $new.space) (($s.spaces|%{"$($_.name):$($_.color)"}) -join ',')
 Cmd $o 'space-edit-dialog:0';$d=Dialog $o 'Edit Kumo';Name $d 'Projects';Click $d 415;Click $d 1;Start-Sleep -Milliseconds 400;$s=State $o
 Check 'the dialog renames and recolours a space' ($s.spaces[0].name -eq 'Projects' -and $s.spaces[0].color -eq 'Pink') "$($s.spaces[0].name):$($s.spaces[0].color)"
 Cmd $o 'space-edit-dialog:0';$d=Dialog $o 'Edit Kumo';Name $d 'Discarded';Click $d 2;Start-Sleep -Milliseconds 400;$s=State $o
 Check 'cancel leaves the space unchanged' ($s.spaces[0].name -eq 'Projects') $s.spaces[0].name
 # The selected tab is outside the space, so its collapsed state is what comes back (showing a tab opens its space).
 $before=$s.tabs.Count;Cmd $o 'select:0';Cmd $o 'space-toggle:0';Cmd $o 'space-remove:1';$s=State $o
 Check 'removing a space keeps its tabs' ($s.spaces.Count -eq 1 -and $s.tabs.Count -eq $before -and ($s.tabs|?{$_.id -eq $lastId}).space -eq '-') (($s.tabs|%{"$($_.id):$($_.space)"}) -join ',')
 $data=$o.data;$kept=@($s.tabs|?{$_.space -eq '0'}).id
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);$o=$null
 $saved=Get-Content (Join-Path $data native-session.v1)
 Check 'the session saves spaces' ($saved[0] -match '^RaijinNativeSession=[234]$' -and @($saved|?{$_ -eq "space`t5`t1`tProjects"}).Count -eq 1) ($saved[0..2] -join ' | ')
 Remove-Item (Join-Path $data security-checks.txt);$o=Start-Owned $false $data;$s=State $o
 $back=@($s.tabs|?{$_.space -eq '0'})
 Check 'spaces and their tabs come back with the session, collapsed state included' ($s.spaces.Count -eq 1 -and $s.spaces[0].name -eq 'Projects' -and $s.spaces[0].collapsed -eq 'true' -and $back.Count -eq $kept.Count -and $s.spaces[0].color -eq 'Pink') "spaces=$($s.spaces.Count) inSpace=$($back.Count)/$($kept.Count) collapsed=$($s.spaces[0].collapsed)"
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);$o=$null

 # Vertical sidebar: headers are rows, space tabs are indented, new tab in space (the full-width sidebar; compact shows space tiles).
 $o=Start-Owned $true;Cmd $o 'slim-sidebar:0'
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),"about:blank`nabout:blank`nabout:blank`n");Start-Sleep 3
 Cmd $o 'space-new:2:2:Research';Cmd $o 'space-move:3:0';$s=State $o
 $h=Xy $s.spaces[0].head;$in=Xy $s.tabs[0].at;$out=Xy $s.tabs[2].at
 Check 'the sidebar shows the space as a row with its tabs indented below it' ($s.tabs[0].space -eq '0' -and $in[1] -gt $h[1] -and $in[0] -gt $h[0] -and $out[0] -eq $h[0] -and $out[1] -gt $in[1]) "head=$($s.spaces[0].head) inSpace=$($s.tabs[0].at) loose=$($s.tabs[2].at)"
 Cmd $o 'space-tab:0';$s=State $o
 $active=$s.tabs|?{$_.active -eq 'true'}
 Check 'new tab in space opens in that space and is selected' ($active.space -eq '0' -and $s.spaces[0].tabs -eq '3') "space=$($active.space) count=$($s.spaces[0].tabs)"
 $o.shotVertical=Shot $o 'spaces-vertical';$shots+=$o.shotVertical
 Cmd $o 'select:3';$h=Xy $s.spaces[0].head;Post $o 0x0201 1 ($h[0]+20) ($h[1]+10);Post $o 0x0202 0 ($h[0]+20) ($h[1]+10);$s=State $o
 Check 'collapsing in the sidebar hides the space tabs and moves later rows up' ($s.spaces[0].collapsed -eq 'true' -and @($s.tabs|?{$_.space -eq '0' -and $_.shown -eq 'True'}).Count -eq 0 -and (Xy $s.tabs[3].at)[1] -lt $out[1]) "collapsed=$($s.spaces[0].collapsed) loose=$($s.tabs[3].at)"
 $o.shotVerticalCollapsed=Shot $o 'spaces-vertical-collapsed';$shots+=$o.shotVerticalCollapsed
 # Tabs opened from a page join the opener's space (2026-12-10): a link (middle-click/Open link in new tab) stays behind the page, a bookmark's Open in new tab comes forward.
 Cmd $o 'select:0';Cmd $o 'page-tab:about:blank';$s=State $o;$active=$s.tabs|?{$_.active -eq 'true'}
 Check 'a link opened in a new tab from a space tab joins that space behind the page' ($s.spaces[0].tabs -eq '4' -and $active.id -eq $s.tabs[0].id -and $s.spaces[0].collapsed -eq 'false') "count=$($s.spaces[0].tabs) active=$($active.id) collapsed=$($s.spaces[0].collapsed)"
 Cmd $o 'page-new-tab:about:blank';$s=State $o;$active=$s.tabs|?{$_.active -eq 'true'}
 Check 'a bookmark opened in a new tab from a space tab opens in that space' ($s.spaces[0].tabs -eq '5' -and $active.space -eq '0') "count=$($s.spaces[0].tabs) activeSpace=$($active.space)"
 $looseBefore=@($s.tabs|?{$_.space -eq '-'}).Count;$loose=@($s.tabs).Count-1;Cmd $o "select:$loose";Cmd $o 'page-tab:about:blank';$s=State $o
 Check 'a link opened from a tab outside spaces stays outside' ($s.spaces[0].tabs -eq '5' -and @($s.tabs|?{$_.space -eq '-'}).Count -eq $looseBefore+1) "count=$($s.spaces[0].tabs) loose=$(@($s.tabs|?{$_.space -eq '-'}).Count) before=$looseBefore"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned windows and data only: fixture command channel, mouse messages posted to the verified owned window (header clicks, drag), and WM_SETTEXT/BM_CLICK on the owned space dialog. Context menus and real pointer/keyboard input are not driven. Assumes 100% display scale.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
