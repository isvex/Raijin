[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native Screenshot Toolkit (ADR 0075) on an owned loopback page of ten 400 px grey bands (plus a 40,000 px page for the size limits). Fixture commands run the same capture code as the menu: visible area,
# full page, a selected area (physical pixels from the page area's corner), the real selection overlay (driven with mouse messages to its own window), and the real result dialog (driven with WM_COMMAND).
# Pixels are read back from the saved PNGs, so the checks prove what was captured, not only that a file exists. The clipboard check runs only when the clipboard is empty (nothing is read) and empties it afterwards; otherwise it is recorded as skipped.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeCapWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeCapWin {
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p, IntPtr a, string c, string t);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string l);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsClipboardFormatAvailable(uint f);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern uint RegisterClipboardFormatW(string n);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, CB c, IntPtr l);
 public static IntPtr FirstEdit(IntPtr parent) { IntPtr r = IntPtr.Zero; EnumChildWindows(parent, (h, l) => { var sb = new StringBuilder(64); GetClassNameW(h, sb, 64); if (sb.ToString() == "Edit") { r = h; return false; } return true; }, IntPtr.Zero); return r; }
 public delegate bool CB(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(CB c, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
 public static IntPtr FindOwned(uint pid, string cls) { IntPtr r = IntPtr.Zero; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) { var sb = new StringBuilder(64); GetClassNameW(h, sb, 64); if (sb.ToString() == cls) { r = h; return false; } } return true; }, IntPtr.Zero); return r; } }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$savedClip=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$colors=@('000000','1c1c1c','383838','545454','707070','8c8c8c','a8a8a8','c4c4c4','e0e0e0','fcfcfc') # greys: saturated colours come back shifted on a colour-managed display, grey steps do not
$bands=-join(0..9|%{"<div id=b$_ style='height:400px;background:#$($colors[$_])'></div>"})
$pages=@{'/bands'="<!doctype html><meta name=color-scheme content=dark><title>Bands</title><body style='margin:0'>$bands";'/huge'="<!doctype html><meta name=color-scheme content=dark><title>Huge</title><body style='margin:0'><div style='height:40000px;background:linear-gradient(#000,#fff)'></div>"}
$port=Free-Port;$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-capture-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data);$out=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-capture-out-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($out) # outside the profile: a screenshot is never written into it
$srv=[Net.HttpListener]::new();$srv.Prefixes.Add("http://127.0.0.1:$port/");$srv.Start()
$ps=[PowerShell]::Create();[void]$ps.AddScript({param($s,$pages)while($s.IsListening){try{$x=$s.GetContext();$h=$pages[$x.Request.Url.AbsolutePath];if(!$h){$h='<title>x</title>'};$b=[Text.Encoding]::UTF8.GetBytes($h);$x.Response.ContentType='text/html; charset=utf-8';$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($srv).AddArgument($pages);[void]$ps.BeginInvoke()
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText(($f+'.tmp'),$v);Move-Item -LiteralPath ($f+'.tmp') -Destination $f -Force;for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Tool{Cmd 'state';$l=(Get-Content (Join-Path $data native-tools-state.txt))[0];if($l -match 'screenshot=([^;]*)'){$Matches[1]}else{''}}
function Wait-Shot($path,[int]$sec=20){for($i=0;$i -lt $sec*4;$i++){if(Test-Path $path){Start-Sleep -Milliseconds 300;return $true};if((Tool) -match '^(failed|refused|unavailable|stale|canceled)'){return $false};Start-Sleep -Milliseconds 250};$false}
function Dims($path){$b=[IO.File]::ReadAllBytes($path);@{w=([int]$b[16]*16777216+[int]$b[17]*65536+[int]$b[18]*256+[int]$b[19]);h=([int]$b[20]*16777216+[int]$b[21]*65536+[int]$b[22]*256+[int]$b[23]);sig=($b[1] -eq 80 -and $b[2] -eq 78 -and $b[3] -eq 71)}}
function Pixel($path,$x,$y){$bmp=[Drawing.Bitmap]::new($path);try{$c=$bmp.GetPixel([Math]::Min($x,$bmp.Width-1),[Math]::Min($y,$bmp.Height-1));'{0:x2}{1:x2}{2:x2}' -f $c.R,$c.G,$c.B}finally{$bmp.Dispose()}}
function Near($a,$b,[int]$tol=12){$ok=$true;for($i=0;$i -lt 3;$i++){if([Math]::Abs([Convert]::ToInt32($a.Substring(2*$i,2),16)-[Convert]::ToInt32($b.Substring(2*$i,2),16)) -gt $tol){$ok=$false}};$ok}
if(-not ('ClipGuard' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;public static class ClipGuard{[DllImport("user32.dll")]public static extern int CountClipboardFormats();[DllImport("user32.dll")]public static extern bool OpenClipboard(IntPtr h);[DllImport("user32.dll")]public static extern bool EmptyClipboard();[DllImport("user32.dll")]public static extern bool CloseClipboard();public static bool Empty(){for(int i=0;i<20;i++){if(OpenClipboard(IntPtr.Zero)){bool ok=EmptyClipboard();CloseClipboard();return ok;}System.Threading.Thread.Sleep(50);}return false;}}'}
# Clipboard rule: the Copy check runs only when the clipboard is empty (format count 0, nothing read); afterwards it is emptied again.
# A non-empty clipboard (someone else's data) is never read, saved, replaced or cleared: the check is recorded as skipped.
function Clip-Free{[ClipGuard]::CountClipboardFormats() -eq 0}
function Go($url){Cmd "navigate-active:http://127.0.0.1:$port/x";Start-Sleep 1;Cmd "navigate-active:$url";Start-Sleep 3} # via another page: a typed address that differs only by its #fragment is a same-document navigation
function Shoot($cmd,$name){$f=Join-Path $out $name;if(Test-Path $f){Remove-Item $f};Cmd "$cmd$f";if(!(Wait-Shot $f)){throw "Capture did not produce $name ($(Tool))"};$f}
try{
 $clipUsed=$false
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;break}catch{}}
 Cmd 'dark-system:light' # pages must not be darkened by the shell's website dark mode, or the colours read back would differ
 Go "http://127.0.0.1:$port/bands"
 Cmd "navigate-active:http://127.0.0.1:$port/bands#b2" 2;Start-Sleep 2;Cmd 'state' 2;$ld=[regex]::Match(@(Get-Content (Join-Path $data native-state.txt) -Encoding UTF8)[0],'loading=(\w+)').Groups[1].Value
 Check 'an address that differs only by its #fragment finishes loading' ($ld -eq 'false') "loading=$ld"
 Go "http://127.0.0.1:$port/bands" # back to the top of the page for the pixel checks
 $f=Shoot 'screenshot-to:' 'visible.png';$v=Dims $f
 Check 'the visible area is saved as a PNG' ($f -and $v.sig -and $v.w -gt 300 -and $v.h -gt 200 -and (Near (Pixel $f 20 20) $colors[0])) "$($v.w)x$($v.h) top=$(Pixel $f 20 20) state=$(Tool)"
 $f=Shoot 'screenshot-full-to:' 'full.png';$fu=Dims $f
 $s=$fu.h/4000.0
 Check 'a full-page capture holds the whole document, not only what is on screen' ($f -and $fu.h -gt 2*$v.h -and [Math]::Abs($fu.w-$v.w) -le 40) "full=$($fu.w)x$($fu.h) visible=$($v.w)x$($v.h) scale=$([Math]::Round($s,3))"
 $ok=$true;$seen=@();for($i=0;$i -lt 10;$i++){$px=Pixel $f ([int]($fu.w/2)) ([int](($i*400+200)*$s));$seen+=$px;if(-not (Near $px $colors[$i])){$ok=$false}}
 Check 'every band from top to bottom is in the full-page picture in order' $ok ($seen -join ',')
 $f=Shoot 'screenshot-area-to:30,20,100,60:' 'area-top.png';$a=Dims $f
 Check 'a selected area has exactly the chosen pixel size and shows the right part of the page' ($f -and [Math]::Abs($a.w-100) -le 1 -and [Math]::Abs($a.h-60) -le 1 -and (Near (Pixel $f 50 30) $colors[0])) "$($a.w)x$($a.h) px=$(if($f){Pixel $f 50 30})"
 Go "http://127.0.0.1:$port/bands#b5"
 $f=Shoot 'screenshot-area-to:30,20,100,60:' 'area-scrolled.png'
 Check 'a selected area on a scrolled page is taken from where the page is now (band 6)' ($f -and (Near (Pixel $f 50 30) $colors[5])) "px=$(if($f){Pixel $f 50 30})"
 Go "http://127.0.0.1:$port/bands"
 1..5|%{Cmd 'zoom:in'};Start-Sleep 1
 $f=Shoot 'screenshot-full-to:' 'full-zoomed.png';$z=Dims $f
 Check 'a zoomed page is captured at the zoomed density' ($f -and $z.h -gt 1.2*$fu.h) "zoomed=$($z.w)x$($z.h) normal=$($fu.w)x$($fu.h)"
 Cmd 'zoom:reset'
 Go "http://127.0.0.1:$port/huge"
 $f=Shoot 'screenshot-full-to:' 'huge.png';$h=Dims $f
 Check 'a 40,000 px page is captured inside the engine and shell size limits' ($f -and $h.h -le 16384 -and $h.w -le 16384 -and $h.w*$h.h -le 16777216 -and $h.h -gt 4000 -and (Near (Pixel $f 5 5) '000000' 40)) "$($h.w)x$($h.h) top=$(if($f){Pixel $f 5 5})"
 # The real overlay: drag a rectangle with mouse messages sent to its own window.
 Go "http://127.0.0.1:$port/bands"
 $f=Join-Path $out 'overlay.png';if(Test-Path $f){Remove-Item $f};Cmd "screenshot-select-to:$f"
 $w=[IntPtr]::Zero;for($i=0;$i -lt 40 -and $w -eq [IntPtr]::Zero;$i++){$w=[NativeCapWin]::FindOwned([uint32]$p.Id,'RaijinSnip');if($w -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}}
 Check 'the selection overlay opens over the page' ($w -ne [IntPtr]::Zero) "window=$w"
 $pt={param($x,$y)[IntPtr]($y*65536+$x)}
 [void][NativeCapWin]::SendMessageW($w,0x201,[IntPtr]1,(& $pt 60 50));[void][NativeCapWin]::SendMessageW($w,0x200,[IntPtr]1,(& $pt 160 90));[void][NativeCapWin]::SendMessageW($w,0x200,[IntPtr]1,(& $pt 260 150));[void][NativeCapWin]::SendMessageW($w,0x202,[IntPtr]0,(& $pt 260 150))
 $got=Wait-Shot $f;$o=if($got){Dims $f}
 Check 'dragging on the overlay captures exactly that rectangle and the overlay closes' ($got -and [Math]::Abs($o.w-200) -le 1 -and [Math]::Abs($o.h-100) -le 1 -and -not [NativeCapWin]::IsWindow($w) -and (Near (Pixel $f 50 50) $colors[0])) "$($o.w)x$($o.h) open=$([NativeCapWin]::IsWindow($w))"
 Cmd "screenshot-select-to:$(Join-Path $out 'never.png')";$w=[IntPtr]::Zero;for($i=0;$i -lt 40 -and $w -eq [IntPtr]::Zero;$i++){$w=[NativeCapWin]::FindOwned([uint32]$p.Id,'RaijinSnip');if($w -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}}
 [void][NativeCapWin]::SendMessageW($w,0x100,[IntPtr]0x1B,[IntPtr]0);Start-Sleep -Milliseconds 600
 Check 'Escape cancels the selection without a capture' (-not [NativeCapWin]::IsWindow($w) -and (Tool) -eq 'canceled' -and -not (Test-Path (Join-Path $out 'never.png'))) "state=$(Tool)"
 Cmd "screenshot-select-to:$(Join-Path $out 'tiny.png')";$w=[IntPtr]::Zero;for($i=0;$i -lt 40 -and $w -eq [IntPtr]::Zero;$i++){$w=[NativeCapWin]::FindOwned([uint32]$p.Id,'RaijinSnip');if($w -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}}
 [void][NativeCapWin]::SendMessageW($w,0x201,[IntPtr]1,(& $pt 80 80));[void][NativeCapWin]::SendMessageW($w,0x202,[IntPtr]0,(& $pt 82 83));Start-Sleep -Milliseconds 600
 Check 'a click without a real drag captures nothing' (-not [NativeCapWin]::IsWindow($w) -and (Tool) -eq 'canceled' -and -not (Test-Path (Join-Path $out 'tiny.png'))) "state=$(Tool)"
 # The real result dialog: size line, preview, Copy puts a bitmap and PNG on the clipboard, Close discards.
 Cmd 'screenshot-dialog:full';$d=[IntPtr]::Zero;for($i=0;$i -lt 80 -and $d -eq [IntPtr]::Zero;$i++){$c=[NativeCapWin]::FindWindowW('#32770','Screenshot');if($c -ne [IntPtr]::Zero){$pid2=[uint32]0;[void][NativeCapWin]::GetWindowThreadProcessId($c,[ref]$pid2);if($pid2 -eq [uint32]$p.Id){$d=$c}};if($d -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 150}}
 $sb=New-Object Text.StringBuilder 200;if($d -ne [IntPtr]::Zero){[void][NativeCapWin]::GetWindowTextW([NativeCapWin]::GetDlgItem($d,901),$sb,200)}
 Check 'the result dialog shows the picture size' ($d -ne [IntPtr]::Zero -and $sb.ToString() -match '^\d+ . \d+ px') $sb.ToString()
 if(Clip-Free){$clipUsed=$true;[void][NativeCapWin]::SendMessageW($d,0x111,[IntPtr]1,[IntPtr]::Zero);Start-Sleep -Milliseconds 800
 $png=[NativeCapWin]::RegisterClipboardFormatW('PNG')
 Check 'Copy puts a bitmap and a lossless PNG on the clipboard and closes the dialog' (([NativeCapWin]::IsClipboardFormatAvailable(2)) -and ([NativeCapWin]::IsClipboardFormatAvailable($png)) -and -not [NativeCapWin]::IsWindow($d) -and (Tool) -like 'copied:*') "state=$(Tool) bitmap=$([NativeCapWin]::IsClipboardFormatAvailable(2)) png=$([NativeCapWin]::IsClipboardFormatAvailable($png))"
 }else{[void][NativeCapWin]::SendMessageW($d,0x111,[IntPtr]2,[IntPtr]::Zero);Start-Sleep -Milliseconds 600;Check 'Copy: skipped (the clipboard was not empty; it was not read or changed)' $true 'skipped'}
 Cmd 'screenshot-dialog:visible';$d=[IntPtr]::Zero;for($i=0;$i -lt 80 -and $d -eq [IntPtr]::Zero;$i++){$c=[NativeCapWin]::FindWindowW('#32770','Screenshot');if($c -ne [IntPtr]::Zero){$d=$c};if($d -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 150}}
 [void][NativeCapWin]::SendMessageW($d,0x111,[IntPtr]2,[IntPtr]::Zero);Start-Sleep -Milliseconds 600
 Check 'Close discards the picture' (-not [NativeCapWin]::IsWindow($d) -and (Tool) -eq 'canceled') "state=$(Tool)"
 # Save as through the real Windows file dialog: open the result dialog, press Save as..., type a path in the file dialog, confirm it, and read the PNG back.
 Cmd 'screenshot-dialog:full';$d=[IntPtr]::Zero;for($i=0;$i -lt 80 -and $d -eq [IntPtr]::Zero;$i++){$c=[NativeCapWin]::FindWindowW('#32770','Screenshot');if($c -ne [IntPtr]::Zero){$d=$c};if($d -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 150}}
 [void][NativeCapWin]::PostMessageW($d,0x111,[IntPtr]903,[IntPtr]::Zero) # posted: the file dialog is modal, so a sent message would not return until it closes
 $fd=[IntPtr]::Zero;for($i=0;$i -lt 80 -and $fd -eq [IntPtr]::Zero;$i++){$fd=[NativeCapWin]::FindWindowW('#32770','Save page screenshot');if($fd -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 150}}
 $saved=Join-Path $out 'real-dialog.png';$edit=[IntPtr]::Zero;if($fd -ne [IntPtr]::Zero){for($i=0;$i -lt 40 -and $edit -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 150;$edit=[NativeCapWin]::FirstEdit($fd)};if($edit -ne [IntPtr]::Zero){[void][NativeCapWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,$saved);[void][NativeCapWin]::PostMessageW($fd,0x111,[IntPtr]1,[IntPtr]::Zero)}}
 for($i=0;$i -lt 60 -and -not (Test-Path $saved);$i++){Start-Sleep -Milliseconds 200};Start-Sleep -Milliseconds 500
 $rd=if(Test-Path $saved){Dims $saved}else{@{w=0;h=0;sig=$false}}
 Check 'Save as through the real file dialog writes a valid PNG and closes the dialog' ($fd -ne [IntPtr]::Zero -and $edit -ne [IntPtr]::Zero -and $rd.sig -and $rd.w -gt 300 -and -not [NativeCapWin]::IsWindow($d) -and (Tool) -like 'saved:*') "dialog=$($fd -ne [IntPtr]::Zero) edit=$($edit -ne [IntPtr]::Zero) $($rd.w)x$($rd.h) state=$(Tool)"
 # Pages that are not websites are refused.
 Cmd 'new-tab';Cmd "screenshot-to:$(Join-Path $out 'internal.png')";Start-Sleep 1
 Check 'a capture of the new-tab page is refused' ((Tool) -eq 'unavailable' -and -not (Test-Path (Join-Path $out 'internal.png'))) "state=$(Tool)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 $srv.Stop();$ps.Dispose()
 Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
 if($clipUsed){[void][ClipGuard]::Empty()}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile and loopback pages only. The clipboard check runs only when the clipboard is empty and empties it afterwards; otherwise it is skipped (nothing read or changed). Save as (a file dialog) is not driven; saving is checked through the fixture path, which uses the same writer.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
