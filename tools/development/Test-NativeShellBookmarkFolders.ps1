[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Bookmark folders (owner request 2026-11-28, Edge parity) on an OWNED disposable profile with loopback pages. Messages go to the owned
# windows only (no keystrokes): folder create/nest/duplicate, moving bookmarks into folders, the bar's folder dropdown with a nested
# submenu (MSAA names, captures), the real bookmark box (title, folder list, New folder inside it, Done, Escape keeps, Remove), rename
# and delete of a folder with its contents, and the saved file (folder lines, paths).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName Accessibility
Add-Type -ReferencedAssemblies Accessibility @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;using Accessibility;
public static class BfWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(EnumProc f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr d,int id);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid g,[MarshalAs(UnmanagedType.IUnknown)]out object o);
 public static IntPtr[] All(int pid,string cls){var list=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(256);GetClassName(h,b,256);if(p==pid&&b.ToString()==cls&&IsWindowVisible(h))list.Add(h);return true;},IntPtr.Zero);return list.ToArray();}
 public static string Text(IntPtr h){var b=new StringBuilder(512);GetWindowText(h,b,512);return b.ToString();}
 public static string Names(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;var b=new StringBuilder();for(int i=1;i<=a.accChildCount;i++)b.Append(a.get_accName(i)+"\n");return b.ToString();}
 public static string Highlighted(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;for(int i=1;i<=a.accChildCount;i++){if(((int)a.get_accState(i)&0x84)!=0)return a.get_accName(i);}return "";}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/bkfolders-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();Write-Output 'listening';try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){}
 $name=if($line -match 'GET /(\w+)'){$matches[1]}else{'x'}
 $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Page $name - Test Site</title><link rel=icon href='data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 viewBox=%220 0 16 16%22%3E%3Crect width=%2216%22 height=%2216%22 fill=%22%23e5484d%22/%3E%3C/svg%3E'><p>$name</p>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20};Start-Sleep -Milliseconds 400}
function Visit([string]$name){
 Cmd "navigate-active:$base/$name"
 $clock=[Diagnostics.Stopwatch]::StartNew()
 do {
  $title=[BfWin]::Text($h)
  if($title -like "Page $name - Test Site*"){return}
  Start-Sleep -Milliseconds 150
 } while($clock.Elapsed.TotalSeconds -lt 25)
 throw "The fixture page $name did not load. Window title: $title"
}
function Result{$f=Join-Path $data 'native-bookmark-folder-result.txt';if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
function Icons{$d=Join-Path $data 'native-bookmark-icons';@(if(Test-Path $d){Get-ChildItem $d -Filter *.png -File})}
function Books{$f=Join-Path $data 'native-bookmarks.v1';if(Test-Path $f){[IO.File]::ReadAllText($f)}else{''}}
function Line($url){(Books) -split "`n" | ?{$_ -like "$url`t*"} | Select -First 1}
function Dialog($title){$d=$null;for($i=0;$i -lt 40 -and -not $d;$i++){Start-Sleep -Milliseconds 100;$d=[BfWin]::All($p.Id,'#32770')|?{[BfWin]::Text($_) -eq $title}|Select -First 1};$d}
function Menus{@([BfWin]::All($p.Id,'#32768'))}
function Shot($h,$file){$r=New-Object BfWin+RECT;[void][BfWin]::GetWindowRect($h,[ref]$r);$b=[Drawing.Bitmap]::new($r.R-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][BfWin]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save($file)}finally{$g.Dispose();$b.Dispose()}}
function Command($w,$id){[void][BfWin]::PostMessageW($w,0x111,[IntPtr]$id,[BfWin]::GetDlgItem($w,$id))}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port
 $listening=$false
 for($i=0;$i -lt 100 -and !$listening;$i++){
  $listening='listening' -in @(Receive-Job $server)
  if(!$listening){Start-Sleep -Milliseconds 100}
 }
 if(!$listening){throw 'Bookmark fixture server did not start'}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3;$h=$p.MainWindowHandle
 foreach($n in 'alpha','beta'){Visit $n;Cmd 'bookmark'}
 Check 'two pages saved on the bar' ((Line "$base/alpha") -and (Line "$base/beta")) ((Books) -replace "`n",' | ')
 for($i=0;$i -lt 50 -and (Icons).Count -eq 0;$i++){Start-Sleep -Milliseconds 100};$ic=@(Icons);$sig=if($ic.Count){[IO.File]::ReadAllBytes($ic[0].FullName)[0..7] -join ','}else{''}
 Check 'the bar keeps the visited site''s own icon, one file per site' ($ic.Count -eq 1 -and $sig -eq '137,80,78,71,13,10,26,10') "files=$($ic.Count) sig=$sig"
 # Folders: create, nest, refuse a duplicate.
 Cmd 'bookmark-folder-new:|Work';$r1=Result;Cmd 'bookmark-folder-new:Work|Sub';$r2=Result;Cmd 'bookmark-folder-new:|Work';$r3=Result
 Check 'a folder is created on the bar and one nested inside it' ($r1 -eq 'Ok("Work")' -and $r2 -eq 'Ok("Work / Sub")') "$r1 $r2"
 Check 'a duplicate folder name is refused' ($r3 -like 'Err(*') $r3
 Check 'empty folders are saved as folder lines' ((Books) -match "(?m)^folder`tWork$" -and (Books) -match "(?m)^folder`tWork / Sub$") ((Books) -replace "`n",' | ')
 Cmd "bookmark-set:$base/alpha|Alpha|Work / Sub";Cmd "bookmark-set:$base/beta|Beta|Work"
 Check 'bookmarks move into folders with their new names' ((Line "$base/alpha") -match "`tWork / Sub`tAlpha$" -and (Line "$base/beta") -match "`tWork`tBeta$") "$(Line "$base/alpha") || $(Line "$base/beta")"
 # The bar: the folder button is the only one, at the left; its dropdown nests Sub (then Alpha) and lists Beta.
 Cmd state
 $preferences=Get-Content (Join-Path $data 'native-preferences-state.txt') -Raw
 if($preferences -notmatch 'contentLeft=(\d+);contentTop=(\d+)'){throw 'Owned window did not report its content bounds'}
 $dpi=[BfWin]::GetDpiForWindow($h)/96
 $left=[int]$Matches[1];$top=[int]$Matches[2];$bar=[math]::Round(34*$dpi)
 $x=$left+[int](30*$dpi);$y=$top-[int]($bar/2);$menu=$null
 [void][BfWin]::PostMessageW($h,0x201,[IntPtr]1,[IntPtr](($y -shl 16) -bor $x))
 [void][BfWin]::PostMessageW($h,0x202,[IntPtr]0,[IntPtr](($y -shl 16) -bor $x))
 for($i=0;$i -lt 20 -and -not $menu;$i++){Start-Sleep -Milliseconds 80;$menu=(Menus)|Select -First 1}
 Check 'clicking the folder on the bar opens its dropdown' ($null -ne $menu) "page top $top, bar $bar"
 $names=if($menu){([BfWin]::Names($menu) -split "`n"|%{$_.Trim()}|?{$_})}else{@()}
 Check 'the dropdown shows the subfolder, then the folder''s bookmark' (($names -join '|') -eq 'Sub|Beta') ($names -join '|')
 if($menu){Shot $menu ([IO.Path]::ChangeExtension($Output,'folder-menu.png'))
  [void][BfWin]::PostMessageW($menu,0x0102,[IntPtr][int][char]'s',[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  if([BfWin]::Highlighted($menu) -eq 'Sub'){[void][BfWin]::PostMessageW($menu,0x0100,[IntPtr]0x27,[IntPtr]::Zero)}
  $sub=$null;for($i=0;$i -lt 30 -and -not $sub;$i++){Start-Sleep -Milliseconds 100;$sub=(Menus)|?{$_ -ne $menu}|Select -First 1}
  $subNames=if($sub){([BfWin]::Names($sub) -split "`n"|%{$_.Trim()}|?{$_})}else{@()}
  Check 'the subfolder opens as a nested menu with its bookmark' (($subNames -join '|') -eq 'Alpha') ($subNames -join '|')
  if($sub){Shot $sub ([IO.Path]::ChangeExtension($Output,'folder-submenu.png'))}
  [void][BfWin]::SendMessageW($h,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300}
 # The bookmark box for a page not yet saved: saved at once, "Bookmark added", folder list = bar + Work + Sub.
 Visit gamma;Cmd 'bookmark-box';$box=Dialog 'Bookmark added'
 Check 'the star saves the page and opens the bookmark box' ($null -ne $box -and (Line "$base/gamma")) "box=$box line=$(Line "$base/gamma")"
 if($box){
  $combo=[BfWin]::GetDlgItem($box,403);$count=[int][BfWin]::SendMessageW($combo,0x146,[IntPtr]::Zero,[IntPtr]::Zero);$sel=[int][BfWin]::SendMessageW($combo,0x147,[IntPtr]::Zero,[IntPtr]::Zero)
  Check 'the folder list offers the bar and every folder, the bar selected' ($count -eq 3 -and $sel -eq 0) "count=$count sel=$sel"
  Shot $box ([IO.Path]::ChangeExtension($Output,'box.png'))
  Command $box 404;$ask=Dialog 'New folder'
  Check 'New folder in the box asks for a name' ($null -ne $ask) "$ask"
  if($ask){[void][BfWin]::SendMessageW([BfWin]::GetDlgItem($ask,401),0x000C,[IntPtr]::Zero,'Deep');Command $ask 1;Start-Sleep -Milliseconds 600}
  $count2=[int][BfWin]::SendMessageW($combo,0x146,[IntPtr]::Zero,[IntPtr]::Zero);$sel2=[int][BfWin]::SendMessageW($combo,0x147,[IntPtr]::Zero,[IntPtr]::Zero)
  Check 'the new folder is added to the list and selected' ($count2 -eq 4 -and $sel2 -gt 0) "count=$count2 sel=$sel2"
  [void][BfWin]::SendMessageW([BfWin]::GetDlgItem($box,401),0x000C,[IntPtr]::Zero,'Gamma');Command $box 1;Start-Sleep -Milliseconds 800
  Check 'Done saves the name and the chosen folder' ((Line "$base/gamma") -match "`tDeep`tGamma$") (Line "$base/gamma")
 }
 # Escape keeps a just-saved bookmark (as Edge's flyout); Remove in the box deletes it.
 Visit delta;Cmd 'bookmark-box';$box=Dialog 'Bookmark added'
 if($box){Command $box 2;Start-Sleep -Milliseconds 800}
 Check 'Escape keeps the bookmark as saved' ($null -ne $box -and (Line "$base/delta") -match "`t`tPage delta$") (Line "$base/delta")
 Cmd 'bookmark-box';$box=Dialog 'Edit bookmark'
 Check 'the star on a saved page opens Edit bookmark' ($null -ne $box) "$box"
 if($box){Command $box 405;Start-Sleep -Milliseconds 800}
 Check 'Remove in the box deletes the bookmark' (-not (Line "$base/delta")) ((Books) -replace "`n",' | ')
 # Rename moves the contents; delete removes the folder with its bookmarks and subfolders.
 Cmd 'bookmark-folder-rename:Work|Job';$rr=Result
 Check 'renaming a folder moves its bookmarks and subfolders' ($rr -eq 'Ok("Job")' -and (Line "$base/alpha") -match "`tJob / Sub`tAlpha$" -and (Line "$base/beta") -match "`tJob`tBeta$" -and (Books) -match "(?m)^folder`tJob / Sub$") "$rr | $(Line "$base/alpha")"
 Cmd 'bookmark-folder-delete:Job';$rd=Result
 Check 'deleting a folder removes it with its two bookmarks' ($rd -eq 'Ok(2)' -and -not (Line "$base/alpha") -and -not (Line "$base/beta") -and (Books) -notmatch "(?m)^folder`tJob") "$rd | $((Books) -replace "`n",' | ')"
 Check 'other folders and bookmarks stay' ((Line "$base/gamma") -and (Books) -match "(?m)^folder`tDeep$") ((Books) -replace "`n",' | ')
 Check 'the site''s icon stays while one of its bookmarks remains' ((Icons).Count -eq 1) "files=$((Icons).Count)"
 Cmd 'bookmark-folder-delete:Deep';[void](Result)
 Check 'removing the site''s last bookmark deletes its saved icon' (-not (Line "$base/gamma") -and (Icons).Count -eq 0) "files=$((Icons).Count)"
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 22){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
