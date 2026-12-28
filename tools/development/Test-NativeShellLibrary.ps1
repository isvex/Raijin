[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native bookmarks and history (0.9.42+): star toggle, Bookmarks/History pages (filter, open, remove, clear), WPF JSON
# export/import, profile-path refusal, history format 2 with removals, and private windows (bookmarks in memory, no
# history). Owned data folders and a loopback page server; fixture command channel only (no keystrokes).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativeLibWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativeLibWin {
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@();$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-library-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data,[switch]$Private){
 $a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$a+='--private'}
 $p=Start-Process $NativeExe -ArgumentList $a -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$p.Refresh();$o.h=$p.MainWindowHandle;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Lib($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-library-state.txt));@{head=(Parse $l[0]);page=(Parse $l[1]);rows=@($l|?{$_ -match '^row='}|%{$_.Substring(4)})}}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Shot($o,$name){$r=New-Object NativeLibWin+RECT;[void][NativeLibWin]::GetWindowRect($o.h,[ref]$r);$b=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativeLibWin]::PrintWindow($o.h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Library $path</title><h1>$path</h1>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$files=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-library-files-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($files)
try{
 $base="http://127.0.0.1:$port"
 $data=New-Data;$o=Start-Owned $data
 Cmd $o "navigate-active:$base/a";Start-Sleep 2;[IO.File]::WriteAllText((Join-Path $data open.txt),"$base/b`n$base/c`n");Start-Sleep 4
 # Star: add, remove, add (Ctrl+D and the star share one action).
 Cmd $o 'bookmark';$l1=(Lib $o).head;Cmd $o 'bookmark';$l2=(Lib $o).head;Cmd $o 'bookmark';Cmd $o 'select:0';Cmd $o 'bookmark';$l3=(Lib $o).head
 $saved=[IO.File]::ReadAllText((Join-Path $data native-bookmarks.v1))
 Check 'the star adds and removes the current page' ($l1.starred -eq 'true' -and $l1.bookmarks -eq '1' -and $l2.starred -eq 'false' -and $l2.bookmarks -eq '0' -and $l3.bookmarks -eq '2') "add=$($l1.bookmarks) remove=$($l2.bookmarks) two=$($l3.bookmarks)"
 Check 'bookmarks are saved for the profile' ($saved.StartsWith("RaijinNativeBookmarks=1`n") -and $saved.Contains("$base/a`t") -and $saved.Contains("$base/c`t")) ($saved -replace "`n",' | ')
 # Bookmarks page: filter, open in a new tab, remove.
 Cmd $o 'library:bookmarks';$lib=Lib $o;$t=Tabs $o
 Check 'the Bookmarks page opens in its own tab with every bookmark' ($lib.page.open -eq 'true' -and $lib.page.kind -eq 'bookmarks' -and $lib.page.visible -eq 'true' -and $lib.page.rows -eq '2' -and $t.Count -eq 4) "rows=$($lib.page.rows) tabs=$($t.Count)"
 $o.shotB=Shot $o 'library-bookmarks';$shots+=$o.shotB
 Cmd $o 'library-filter:/c';$lib=Lib $o
 Check 'the filter narrows the list' ($lib.page.rows -eq '1' -and $lib.rows[0] -eq "$base/c") ($lib.rows -join ',')
 Cmd $o 'library-open:0';Start-Sleep 3;$t=Tabs $o
 Check 'open loads the bookmark in a new tab' ($t.Count -eq 5 -and $t[4].active -eq 'true' -and (Lib $o).head.starred -eq 'true') "tabs=$($t.Count)"
 Cmd $o 'library:bookmarks';Cmd $o 'library-filter:';$i=[array]::IndexOf((Lib $o).rows,"$base/a");Cmd $o "library-remove:$i";$lib=Lib $o
 Check 'remove takes the bookmark off the page and the file' ($lib.page.rows -eq '1' -and $lib.head.bookmarks -eq '1' -and ![IO.File]::ReadAllText((Join-Path $data native-bookmarks.v1)).Contains("$base/a`t")) "rows=$($lib.page.rows) note=$($lib.page.note)"
 # Export and import in the WPF JSON format; never into the browser profile.
 $out=Join-Path $files 'export.json';Cmd $o "library-export:$out";$json=if(Test-Path $out){[IO.File]::ReadAllText($out)}else{''}
 Check 'export writes the WPF bookmarks format' ($json -match '"Url": "http://127\.0\.0\.1:\d+/c"' -and $json -match '"VisitedAt": "\d{4}-' -and (Lib $o).page.note -like 'Exported 1*') $json
 $in=Join-Path $files 'import.json';[IO.File]::WriteAllText($in,"[{`"Title`":`"One`",`"Url`":`"https://one.test/`",`"VisitedAt`":`"2026-01-01T10:00:00`"},{`"Title`":`"Two`",`"Url`":`"https://two.test/`",`"Folder`":`"Work`"},{`"Url`":`"$base/c`"},{`"Url`":`"javascript:alert(1)`"}]")
 $lease=[IO.File]::Open((Join-Path $data native-bookmarks.lock),'OpenOrCreate','Write','None')
 try{
  Cmd $o "library-import:$in";$busy=Lib $o
  Check 'bookmark import preserves the saved list while another writer holds the lease' ($busy.head.bookmarks -eq '1' -and $busy.page.note -like '*Another window*') $busy.page.note
 }finally{$lease.Dispose()}
 Cmd $o "library-import:$in";$lib=Lib $o
 Check 'import adds new web bookmarks only' ($lib.head.bookmarks -eq '3' -and $lib.page.note -eq 'Imported 2 bookmarks.' -and $lib.rows -contains 'https://two.test/') "count=$($lib.head.bookmarks) note=$($lib.page.note)"
 Cmd $o "library-export:$(Join-Path $data 'inside.json')";$lib=Lib $o
 Check 'export is refused inside the browser profile' ($lib.page.note -like '*outside the browser profile*' -and !(Test-Path (Join-Path $data 'inside.json'))) $lib.page.note
 # History page: newest first with visit times; remove one; clear.
 Cmd $o 'library:history';$lib=Lib $o;$t=Tabs $o
 Check 'the History page keeps a separate tab and lists pages newest first' ($lib.page.kind -eq 'history' -and $t.Count -eq 6 -and [int]$lib.page.rows -ge 3 -and $lib.rows[0] -eq "$base/c") ($lib.rows -join ',')
 $o.shotH=Shot $o 'library-history';$shots+=$o.shotH
 $gone=$lib.rows[1];Cmd $o 'library-remove:1';$lib=Lib $o;$hist=[IO.File]::ReadAllText((Join-Path $data native-history.v1))
 Check 'removing a history entry also removes it from the saved history' ($lib.rows -notcontains $gone -and $hist.StartsWith("RaijinNativeHistory=2`n") -and !$hist.Contains("$gone`t")) "removed=$gone"
 Cmd $o 'library-clear';$lib=Lib $o
 Check 'clear history empties the list and the file but keeps bookmarks' ($lib.page.rows -eq '0' -and $lib.head.history -eq '0' -and $lib.head.bookmarks -eq '3' -and [IO.File]::ReadAllText((Join-Path $data native-history.v1)) -eq "RaijinNativeHistory=2`n") "rows=$($lib.page.rows) bookmarks=$($lib.head.bookmarks)"
 Cmd $o 'state';$state=[IO.File]::ReadAllText((Join-Path $data native-tools-state.txt))
 Check 'clear history also clears the engine''s own visit database' ($state.Contains('cleared:4096:0')) ([regex]::Match($state,'(cleared|failed|started):[0-9:\-]+').Value)
 # Private window: saved bookmarks shown, changes kept in memory, no history.
 $before=[IO.File]::ReadAllText((Join-Path $data native-bookmarks.v1))
 $pv=Start-Owned $data -Private;Cmd $pv "navigate-active:$base/p";Start-Sleep 3;Cmd $pv 'bookmark';Cmd $pv 'library:history';$plib=Lib $pv;Cmd $pv 'library:bookmarks';$pb=Lib $pv
 Check 'a private window shows saved bookmarks, keeps its own in memory and records no history' ($pb.page.rows -eq '4' -and $plib.page.rows -eq '0' -and [IO.File]::ReadAllText((Join-Path $data native-bookmarks.v1)) -eq $before) "bookmarks=$($pb.page.rows) history=$($plib.page.rows)"
 Stop-Owned $pv;Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned windows/data and a loopback server; fixture command channel only. The star click, Ctrl+D/H/Shift+O keys, the list by real keyboard/mouse, the clear-history question and the file pickers are not driven.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
