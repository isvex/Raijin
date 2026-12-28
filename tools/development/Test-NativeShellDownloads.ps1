[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$ReviewOnly)
# Native downloads (0.9.38+, ADR 0021) with owned loopback servers and owned data folders. Fixture runs save into
# <data>\downloads (never the person's Downloads folder). Fixture command channel only; no input.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeDlWin2' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeDlWin2 { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 delegate bool EnumWindow(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindow f, IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h,StringBuilder cls,int max);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool repaint);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,StringBuilder text);
 public static string Text(IntPtr h){var s=new StringBuilder(512);SendMessageW(h,13,(IntPtr)s.Capacity,s);return s.ToString();}
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
 public static IntPtr OwnedPanel(int pid){IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{uint owner;GetWindowThreadProcessId(h,out owner);if(owner!=pid)return true;var cls=new StringBuilder(128);GetClassNameW(h,cls,cls.Capacity);if(cls.ToString()!="RaijinDownloads")return true;result=h;return false;},IntPtr.Zero);return result;}
}
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new();$jobs=@();$shots=@()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
# One server per behaviour so a slow transfer never blocks another: full, slow (2 MB in 32 KB steps) and cut (claims 1 MB, sends 64 KB, closes).
function Start-Server($mode){$port=Free-Port;$script:jobs+=Start-Job -ArgumentList $port,$mode -ScriptBlock{param($port,$mode)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5)
 try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$s.ReadTimeout=2000;$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){} # a connection opened ahead of time and left idle must not block the next one
  if(!$line){continue}
  $name=(($line -split ' ')[1]).Trim('/');$size=switch($mode){'full'{200KB}'slow'{2MB}'cut'{1MB}}
  if($mode -eq 'full' -and $name -match '^launch-(keep|delete)$'){
   $choice=$Matches[1]
   $body=[Text.Encoding]::UTF8.GetBytes(("<!doctype html><title>Owned download review fixture</title><script>setTimeout(()=>location.href='/review-{0}.exe',4500)</script>" -f $choice))
   $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
   $s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length);continue
  }
  $h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=`"$name`"`r`nContent-Length: $size`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length)
  $chunk=[byte[]]::new(32KB);for($i=0;$i -lt $chunk.Length;$i++){$chunk[$i]=$i%251}
  $sent=0;$limit=if($mode -eq 'cut'){64KB}else{$size}
  while($sent -lt $limit){$n=[Math]::Min($chunk.Length,$limit-$sent);$s.Write($chunk,0,$n);$sent+=$n;if($mode -eq 'slow'){Start-Sleep -Milliseconds 90}}
  $s.Flush()}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}};$port}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-downloads-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data,[switch]$Private){$args=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$args+='--inprivate'}
 $p=Start-Process $NativeExe -ArgumentList $args -PassThru;$o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250}
 $ready=$false;for($i=0;$i -lt 60;$i++){Cmd $o state;$text=Get-Content (Join-Path $data native-state.txt) -Raw;if($text -match 'document=[1-9][0-9]*;'){$ready=$true;break};Start-Sleep -Milliseconds 100}
 if(!$ready){throw 'Owned download fixture never committed its protected initial document.'}
 # A brand-new profile: the engine can abort a page started within its first moments, while it applies its own first-run setup
 # (status ConnectionAborted, no request made; 2 of 50 starts, none of 25 after 3 s; 2026-12-17).
 Start-Sleep -Seconds 3;$o}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Dl($o){Cmd $o 'state';$lines=@(Get-Content (Join-Path $o.data native-downloads-state.txt));$panel=$lines[0] -like 'panel=true*';$focus=([regex]::Match($lines[0],'(?:^|;)focus=([^;]*)')).Groups[1].Value
 $items=@($lines|?{$_ -like 'd=*'}|%{$m=@{};foreach($pair in ($_ -split ';',15)){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]@{state=[int]$m.state;reason=[int]$m.reason;paused=$m.paused -eq 'true';running=$m.running -eq 'true';canResume=$m.canResume -eq 'true';received=[int64]$m.received;total=[int64]$m.total;history=$m.history -eq 'true';actions=$m.actions;path=$m.path;uri=$m.uri}})
 [pscustomobject]@{panel=$panel;focus=$focus;items=$items}}
function Wait-Dl($o,$index,[scriptblock]$until,[int]$seconds=30){for($i=0;$i -lt $seconds*2;$i++){$d=(Dl $o).items;if($d.Count -gt $index -and (& $until $d[$index])){return $d[$index]};Start-Sleep -Milliseconds 500};$d=(Dl $o).items;if($d.Count -gt $index){$d[$index]}else{$null}}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
# Owned windows only: the browser window and its downloads panel are each printed (PrintWindow), never the screen.
function Shot($o,$name){$o.p.Refresh();$h=$o.p.MainWindowHandle;$r=New-Object NativeDlWin2+RECT;[void][NativeDlWin2]::GetWindowRect($h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativeDlWin2]::PrintWindow($h,$dc,2);$g.ReleaseHdc($dc)
 $panel=[NativeDlWin2]::OwnedPanel($o.p.Id)
 if($panel -ne [IntPtr]::Zero -and [NativeDlWin2]::IsWindowVisible($panel)){$pr=New-Object NativeDlWin2+RECT;[void][NativeDlWin2]::GetWindowRect($panel,[ref]$pr);$pb=New-Object Drawing.Bitmap ($pr.R-$pr.L),($pr.B-$pr.T);$pg=[Drawing.Graphics]::FromImage($pb);$pdc=$pg.GetHdc();[void][NativeDlWin2]::PrintWindow($panel,$pdc,2);$pg.ReleaseHdc($pdc);$pg.Dispose();$g.DrawImage($pb,$pr.L-$r.L,$pr.T-$r.T);$pb.Dispose()}
 $g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
function Panel-Hash($panel,$name){$r=New-Object NativeDlWin2+RECT;[void][NativeDlWin2]::GetWindowRect($panel,[ref]$r);$b=[Drawing.Bitmap]::new($r.R-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b)
 try{$dc=$g.GetHdc();try{if(![NativeDlWin2]::PrintWindow($panel,$dc,2)){throw 'Owned panel capture failed'}}finally{$g.ReleaseHdc($dc)};$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$script:shots+=$f
 # The hash leaves out the right-hand 18 px: the panel's overlay scrollbar fades out on a timer, which is not a change of the visible rows
 # (2026-11-17: a repeated capture differed only there).
 $c=$b.Clone((New-Object Drawing.Rectangle(0,0,[Math]::Max(1,$b.Width-18),$b.Height)),$b.PixelFormat);try{$ms=New-Object IO.MemoryStream;$c.Save($ms,[Drawing.Imaging.ImageFormat]::Png);[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($ms.ToArray())).Replace('-','')}finally{$c.Dispose()}}finally{$g.Dispose();$b.Dispose()}}
function Test-ManagementReview($full){
 # Review two inert loopback attachments with an .exe filename. The fixture bytes are never executed.
 $data=New-Data;$o=Start-Owned $data
 Cmd $o "navigate-active:http://127.0.0.1:$full/launch-keep"
 Cmd $o 'library:downloads'
 $one=Wait-Dl $o 0 {param($x)$x.actions -eq 'Keep file+Delete file'}
 $o.p.Refresh()
 $library=[NativeDlWin2]::FindWindowExW($o.p.MainWindowHandle,[IntPtr]::Zero,'RaijinLibrary','Downloads')
 $owner=0;[void][NativeDlWin2]::GetWindowThreadProcessId($library,[ref]$owner)
 if($owner -ne $o.p.Id){throw 'Owned Downloads page missing'}
 $label=[NativeDlWin2]::GetDlgItem($library,316)
 $keep=[NativeDlWin2]::GetDlgItem($library,317)
 $delete=[NativeDlWin2]::GetDlgItem($library,318)
 Check 'the first file is shown for review without an overlapping panel' ($one.actions -eq 'Keep file+Delete file' -and [NativeDlWin2]::IsWindowVisible($keep) -and [NativeDlWin2]::Text($label) -like 'review-keep.exe*' -and !(Dl $o).panel) ([NativeDlWin2]::Text($label))
 $script:shots+=Shot $o 'downloads-management-review'
 Cmd $o 'select:0';Cmd $o "navigate-active:http://127.0.0.1:$full/launch-delete"
 Cmd $o 'library:downloads'
 $two=Wait-Dl $o 1 {param($x)$x.actions -eq 'Keep file+Delete file'}
 Check 'a second warning keeps the original file in the decision card' ($two.actions -eq 'Keep file+Delete file' -and [NativeDlWin2]::Text($label) -like 'review-keep.exe*') ([NativeDlWin2]::Text($label))
 [void][NativeDlWin2]::SendMessageW($keep,0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 $done=Wait-Dl $o 0 {param($x)$x.state -eq 2}
 Check 'Keep answers only the first file and the card advances' ($done.state -eq 2 -and (Test-Path (Join-Path $data 'downloads\review-keep.exe')) -and [NativeDlWin2]::Text($label) -like 'review-delete.exe*') ([NativeDlWin2]::Text($label))
 [void][NativeDlWin2]::SendMessageW($delete,0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 $rejected=Wait-Dl $o 1 {param($x)$x.state -eq 1}
 Check 'Delete discards the second file and removes the decision card' ($rejected.state -eq 1 -and !(Test-Path (Join-Path $data 'downloads\review-delete.exe')) -and ![NativeDlWin2]::IsWindowVisible($delete)) "state=$($rejected.state)"
 Stop-Owned $o
}
try{
 if($ReviewOnly){$full=Start-Server 'full';Start-Sleep 1;Test-ManagementReview $full;return}
 $full=Start-Server 'full';$slow=Start-Server 'slow';$cut=Start-Server 'cut';Start-Sleep 1
 $data=New-Data;$o=Start-Owned $data
 # 1. A complete download, saved in the owned folder, panel shown instead of the default flyout.
 Cmd $o "navigate-active:http://127.0.0.1:$full/file.bin"
 $d=Wait-Dl $o 0 {param($x)$x.state -eq 2}
 $file=Join-Path $data 'downloads\file.bin'
 Check 'a download completes into the owned folder' ($d.state -eq 2 -and !$d.running -and (Test-Path $file) -and (Get-Item $file).Length -eq 200KB -and $d.received -eq 200KB) ($d|ConvertTo-Json -Compress)
 Check 'the downloads panel opens for a new download' ((Dl $o).panel) 'panel=true'
 Check 'a finished download offers Open and Show in folder' ((Dl $o).items[0].actions -eq 'Open+Show in folder') (Dl $o).items[0].actions
 # 2. Pause and resume a slow transfer; it completes.
 Cmd $o "navigate-active:http://127.0.0.1:$slow/slow.bin"
 $d=Wait-Dl $o 1 {param($x)$x.state -eq 0 -and $x.received -gt 64KB}
 Check 'a slow transfer reports bytes before completion' ($d.state -eq 0 -and $d.received -gt 64KB -and $d.received -lt $d.total) ($d|ConvertTo-Json -Compress)
 Cmd $o 'download-pause:1';$p1=(Dl $o).items[1];Start-Sleep 2;$p2=(Dl $o).items[1]
 Check 'pause stops progress and offers resume' ($p1.actions -eq 'Resume+Cancel' -and $p1.paused -and $p1.canResume -and $p1.running -and $p2.received -eq $p1.received) "received $($p1.received) -> $($p2.received) paused=$($p1.paused) canResume=$($p1.canResume)"
 $shots+=Shot $o 'downloads-panel-paused'
 # Keyboard: Clear, then the newest row's Resume and Cancel; Down moves, Enter acts (keys posted to the owned panel).
 Cmd $o 'downloads-keyboard';$k0=(Dl $o).focus
 $panel=[NativeDlWin2]::OwnedPanel($o.p.Id);if($panel -eq 0){throw 'Owned downloads panel is missing.'}
 [void][NativeDlWin2]::PostMessageW($panel,0x0100,[IntPtr]0x28,[IntPtr]::Zero);Start-Sleep -Milliseconds 300;$k1=(Dl $o).focus
 [void][NativeDlWin2]::PostMessageW($panel,0x0100,[IntPtr]0x0D,[IntPtr]::Zero);Start-Sleep -Milliseconds 500;$after=(Dl $o).items[1]
 Check 'the panel is keyboard operable: Down reaches Resume and Enter resumes' ($k0 -eq 'Clear' -and $k1 -eq 'Resume' -and !$after.paused) "focus $k0 -> $k1, paused after Enter=$($after.paused)"
 $d=Wait-Dl $o 1 {param($x)$x.state -eq 2} 60
 [void][NativeDlWin2]::PostMessageW($panel,0x0100,[IntPtr]0x1B,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
 Check 'Escape closes the panel' (!(Dl $o).panel) 'panel=false'
 Check 'resume continues to completion' ($d.state -eq 2 -and (Get-Item (Join-Path $data 'downloads\slow.bin')).Length -eq 2MB) ($d|ConvertTo-Json -Compress)
 # 3. Cancel.
 Cmd $o "navigate-active:http://127.0.0.1:$slow/cancel.bin"
 $d=Wait-Dl $o 2 {param($x)$x.state -eq 0 -and $x.received -gt 0}
 Cmd $o 'download-cancel:2';$d=Wait-Dl $o 2 {param($x)$x.state -eq 1}
 Check 'cancel ends the transfer as canceled without a finished file' ($d.state -eq 1 -and $d.reason -eq 26 -and !$d.running -and !(Test-Path (Join-Path $data 'downloads\cancel.bin'))) ($d|ConvertTo-Json -Compress)
 # 4. A severed transfer is never shown as done.
 Cmd $o "navigate-active:http://127.0.0.1:$cut/cut.bin";Start-Sleep 10
 $cutItems=@((Dl $o).items|?{$_.uri -like '*cut.bin'})
 Check 'a severed transfer is not reported as completed' ($cutItems.Count -ge 1 -and @($cutItems|?{$_.state -eq 2 -and $_.received -lt 1MB}).Count -eq 0 -and $cutItems[0].state -ne 2) (($cutItems|%{"state=$($_.state) reason=$($_.reason) received=$($_.received) path=$($_.path)"}) -join ' | ')
 Check 'a severed transfer offers Resume or Retry' (@($cutItems|?{$_.actions -match 'Retry|Resume'}).Count -ge 1) (($cutItems|%{$_.actions}) -join ',')
 $all=@((Dl $o).items);$item=@($all|?{$_.actions -match 'Retry|Resume'})[0];$idx=$all.IndexOf($item);Cmd $o "download-$(if($item.actions -match 'Resume'){'resume'}else{'retry'}):$idx";Start-Sleep 8
 Check 'resuming or retrying it keeps one row for the file, never a stale copy beside it (owner, 2026-12-10)' (@((Dl $o).items|?{$_.uri -like '*cut.bin'}).Count -eq 1) ((@((Dl $o).items|?{$_.uri -like '*cut.bin'})|%{"state=$($_.state) reason=$($_.reason) actions=$($_.actions)"}) -join ' | ')
 # 5. Closing a tab keeps its download running.
 Cmd $o "navigate-active:http://127.0.0.1:$full/blank";Start-Sleep 1
 [IO.File]::WriteAllText((Join-Path $data open.txt),"http://127.0.0.1:$slow/retained.bin`n");$n=(Dl $o).items.Count
 $d=Wait-Dl $o $n {param($x)$x.state -eq 0 -and $x.received -gt 0}
 Cmd $o 'state';$tabs=@(Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab='}).Count;Cmd $o "close:$($tabs-1)"
 $d=Wait-Dl $o $n {param($x)$x.state -eq 2} 60
 Check 'closing the source tab keeps its download running to completion' ($d.state -eq 2 -and (Get-Item (Join-Path $data 'downloads\retained.bin')).Length -eq 2MB) ($d|ConvertTo-Json -Compress)
 Stop-Owned $o
 # 6. Normal history survives a restart; Clear removes it.
 $hist=Get-Content (Join-Path $data native-downloads.v1)
 Check 'finished downloads are saved for normal windows' ($hist[0] -eq 'RaijinNativeDownloads=1' -and @($hist|?{$_ -like "d`t2`t*file.bin*"}).Count -eq 1 -and @($hist|?{$_ -like "d`t1`t26`t*cancel.bin*"}).Count -eq 1) ($hist -join ' | ')
 $o=Start-Owned $data;$items=(Dl $o).items
 Check 'history is shown after restart without reconstructing transfers' ($items.Count -ge 4 -and @($items|?{!$_.history -or $_.running}).Count -eq 0) "items=$($items.Count)"
 # The panel keeps to the window and links to the full page (WPF "Open Downloads"), which lists, filters and
 # forgets downloads without deleting files.
 Cmd $o 'downloads';Cmd $o 'state';$head=(Get-Content (Join-Path $data native-downloads-state.txt))[0]
 $fit=[int]([regex]::Match($head,'fit=(\d+)').Groups[1].Value);$shownRows=[int]([regex]::Match($head,'shown=(\d+)').Groups[1].Value)
 Check 'the panel shows the rows that fit the window and a Open Downloads footer' ($head -like '*footer=Open Downloads*' -and $fit -ge 1 -and $shownRows -ge 1 -and $shownRows -le $fit) $head
 # One more finished row so the list overflows the panel (a severed file no longer leaves a duplicate row since 2026-12-10).
 $n=@((Dl $o).items).Count;Cmd $o "navigate-active:http://127.0.0.1:$full/extra.bin";[void](Wait-Dl $o $n {param($x)$x.state -eq 2});$items=(Dl $o).items
 # Force overflow in the owned window, then drive its actual WM_MOUSEWHEEL handler in both directions.
 $o.p.Refresh();$main=$o.p.MainWindowHandle;$rect=New-Object NativeDlWin2+RECT;[void][NativeDlWin2]::GetWindowRect($main,[ref]$rect)
 try{
  [void][NativeDlWin2]::MoveWindow($main,$rect.L,$rect.T,1000,360,$true);Cmd $o downloads
  $panel=[NativeDlWin2]::OwnedPanel($o.p.Id);if($panel -eq 0){throw 'Downloads wheel target is not the owned panel'}
  $start=Panel-Hash $panel 'downloads-wheel-start'
  foreach($cycle in 1..($items.Count+1)){[void][NativeDlWin2]::SendMessageW($panel,0x020A,[IntPtr](-120*65536),[IntPtr]::Zero)};Cmd $o state;$end=Panel-Hash $panel 'downloads-wheel-end'
  foreach($cycle in 1..($items.Count+1)){[void][NativeDlWin2]::SendMessageW($panel,0x020A,[IntPtr](-120*65536),[IntPtr]::Zero)};Cmd $o state;$clamped=Panel-Hash $panel 'downloads-wheel-end-clamped'
  Check 'mouse wheel changes the visible rows and clamps at the last row' ($start -ne $end -and $clamped -eq $end) "first=$start end=$end repeated-end=$clamped"
  foreach($cycle in 1..($items.Count+1)){[void][NativeDlWin2]::SendMessageW($panel,0x020A,[IntPtr](120*65536),[IntPtr]::Zero)};Cmd $o state;$top=Panel-Hash $panel 'downloads-wheel-top'
  foreach($cycle in 1..($items.Count+1)){[void][NativeDlWin2]::SendMessageW($panel,0x020A,[IntPtr](120*65536),[IntPtr]::Zero)};Cmd $o state;$clamped=Panel-Hash $panel 'downloads-wheel-top-clamped'
  Check 'mouse wheel returns to the first row without scrolling above it' ($top -eq $start -and $clamped -eq $start) "first=$start top=$top repeated-top=$clamped"
 }finally{[void][NativeDlWin2]::MoveWindow($main,$rect.L,$rect.T,$rect.R-$rect.L,$rect.B-$rect.T,$true)}
 function Lib{Cmd $o 'state';$t=@(Get-Content (Join-Path $data native-library-state.txt));$m=@{};foreach($pair in ($t[1] -split ';')){$k,$v=$pair -split '=',2;$m[$k]=$v};$m.rowsList=@($t|?{$_ -like 'row=*'}|%{$_.Substring(4)});[pscustomobject]$m}
 Cmd $o 'downloads-full';$lib=Lib
 Check 'the footer opens the full Downloads page with every download' ($lib.open -eq 'true' -and $lib.kind -eq 'downloads' -and [int]$lib.rows -eq $items.Count -and !(Dl $o).panel) "kind=$($lib.kind) rows=$($lib.rows) items=$($items.Count)"
 # Saved records reload in insertion order with one-based IDs. Each visual group is newest first.
 $completed=@();$interrupted=@()
 for($i=$items.Count-1;$i -ge 0;$i--){
   if($items[$i].state -eq 2){$completed+=($i+1)}else{$interrupted+=($i+1)}
 }
 Check 'completed and interrupted records are grouped, newest first within each group' (($lib.rowsList -join ',') -eq (($completed+$interrupted) -join ',')) ($lib.rowsList -join ',')
 $shots+=Shot $o 'downloads-management-page'
 Cmd $o 'library-filter:slow';$filtered=Lib;Cmd $o 'library-filter:'
 Check 'the Downloads page filters by name or source' ([int]$filtered.rows -eq 1) "rows=$($filtered.rows)"
 Cmd $o 'library-filter:/file.bin';$fileRow=Lib
 Check 'the completed fixture file is the only row matching its file name' ([int]$fileRow.rows -eq 1) "rows=$($fileRow.rows)"
 Cmd $o 'library-remove:0';Cmd $o 'library-filter:';$removed=Lib
 Check 'Remove forgets the download but keeps the file' ([int]$removed.rows -eq [int]$lib.rows-1 -and $removed.note -eq 'Removed from history. The file was kept.' -and (Test-Path $file) -and @(Get-Content (Join-Path $data native-downloads.v1)|?{$_ -like "*file.bin*"}).Count -eq 0) "rows=$($removed.rows) note=$($removed.note)"
 $items=(Dl $o).items
 Cmd $o 'downloads-clear';$items=(Dl $o).items;Stop-Owned $o
 Check 'Clear empties the list and the saved history' ($items.Count -eq 0 -and @(Get-Content (Join-Path $data native-downloads.v1)).Count -eq 1) "items=$($items.Count)"
 Test-ManagementReview $full
 # 7. Private windows download but keep no history.
 $pdata=New-Data;$o=Start-Owned $pdata -Private
 Cmd $o "navigate-active:http://127.0.0.1:$full/private.bin";$d=Wait-Dl $o 0 {param($x)$x.state -eq 2}
 Stop-Owned $o
 Check 'private windows download but save no history' ($d.state -eq 2 -and !(Test-Path (Join-Path $pdata native-downloads.v1))) ($d|ConvertTo-Json -Compress)
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 foreach($j in $jobs){Stop-Job $j -ErrorAction SilentlyContinue;Remove-Job $j -Force -ErrorAction SilentlyContinue}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned loopback files and disposable data. Directed messages exercise full-page Keep/Delete and, in the full suite, flyout keyboard and scroll behavior. No downloaded file is run.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
