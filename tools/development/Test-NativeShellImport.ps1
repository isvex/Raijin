[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native browser import (0.9.49+) against OWNED fixture profiles only (RAIJIN_TEST_IMPORT_ROOT, honoured in test mode):
# a Chrome profile with Bookmarks JSON and a History database (made with Windows' winsqlite3), an Edge profile whose
# last-used profile keeps only an encrypted bookmark store, and an HTML export. Never reads the person's real profiles.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeImpSql' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeImpSql {
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_open_v2(byte[] path, out IntPtr db, int flags, IntPtr vfs);
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_exec(IntPtr db, byte[] sql, IntPtr cb, IntPtr arg, IntPtr err);
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_close(IntPtr db);
 public static void Make(string path, string sql){ IntPtr db; if(sqlite3_open_v2(Encoding.UTF8.GetBytes(path+"\0"),out db,6,IntPtr.Zero)!=0) throw new Exception("open"); try{ if(sqlite3_exec(db,Encoding.UTF8.GetBytes(sql+"\0"),IntPtr.Zero,IntPtr.Zero,IntPtr.Zero)!=0) throw new Exception("exec"); } finally { sqlite3_close(db); } }
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Status($o){for($i=0;$i -lt 60;$i++){Cmd $o 'state';$s=(Get-Content (Join-Path $o.data native-import-state.txt) -Raw).Trim();if($s -ne 'Importing…' -and $s -ne "Importing$([char]0x2026)"){return $s};Start-Sleep -Milliseconds 250};$s}
function Lib($o){Cmd $o 'state';Parse ((Get-Content (Join-Path $o.data native-library-state.txt))[0])}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-import-'+[guid]::NewGuid().ToString('N'));$fx=Join-Path $work 'profiles'
$chrome=Join-Path $fx 'Google\Chrome\User Data\Default';$edgeRoot=Join-Path $fx 'Microsoft\Edge\User Data';$edgeP1=Join-Path $edgeRoot 'Profile 1';$edgeDef=Join-Path $edgeRoot 'Default'
foreach($d in $chrome,$edgeP1,$edgeDef){[void][IO.Directory]::CreateDirectory($d)}
[IO.File]::WriteAllText((Join-Path $chrome 'Bookmarks'),'{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"Alpha","url":"https://alpha.test/"},{"type":"url","name":"Bad","url":"javascript:alert(1)"}]},"other":{"type":"folder","name":"Other","children":[{"type":"url","name":"Beta","url":"https://beta.test/x"}]}}}')
$t=(([DateTime]::UtcNow.AddHours(-2).ToFileTimeUtc())/10);$t2=$t+3600000000
[NativeImpSql]::Make((Join-Path $chrome 'History'),"CREATE TABLE urls(id INTEGER PRIMARY KEY,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER,typed_count INTEGER,last_visit_time INTEGER,hidden INTEGER DEFAULT 0);INSERT INTO urls(url,title,last_visit_time,hidden) VALUES('https://gamma.test/','Gamma',$t,0),('https://delta.test/','Delta',$t2,0),('https://hidden.test/','Hidden',$t2,1);")
[IO.File]::WriteAllText((Join-Path $edgeDef 'Bookmarks'),'{"roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","name":"EdgeDefault","url":"https://edge-default.test/"}]}}}')
[IO.File]::WriteAllBytes((Join-Path $edgeP1 'EncryptedBookmarks2'),[byte[]](1..64))
[NativeImpSql]::Make((Join-Path $edgeP1 'History'),"CREATE TABLE urls(id INTEGER PRIMARY KEY,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER,typed_count INTEGER,last_visit_time INTEGER,hidden INTEGER DEFAULT 0);INSERT INTO urls(url,title,last_visit_time) VALUES('https://edge-history.test/','EdgeH',$t);")
[IO.File]::WriteAllText((Join-Path $edgeRoot 'Local State'),'{"profile":{"last_used":"Profile 1"}}')
# Brave and Vivaldi (Chromium formats in their own folders); Vivaldi's Trash folder must never be imported.
$brave=Join-Path $fx 'BraveSoftware\Brave-Browser\User Data\Default';$vivaldi=Join-Path $fx 'Vivaldi\User Data\Default';foreach($d in $brave,$vivaldi){[void][IO.Directory]::CreateDirectory($d)}
[IO.File]::WriteAllText((Join-Path $brave 'Bookmarks'),'{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"BraveB","url":"https://brave-bookmark.test/"}]}}}')
[NativeImpSql]::Make((Join-Path $brave 'History'),"CREATE TABLE urls(id INTEGER PRIMARY KEY,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER,typed_count INTEGER,last_visit_time INTEGER,hidden INTEGER DEFAULT 0);INSERT INTO urls(url,title,last_visit_time) VALUES('https://brave-history.test/','BraveH',$t);")
[IO.File]::WriteAllText((Join-Path $vivaldi 'Bookmarks'),'{"roots":{"bookmark_bar":{"type":"folder","name":"Bookmarks","children":[{"type":"url","name":"VivaldiB","url":"https://vivaldi-bookmark.test/"},{"type":"folder","name":"Trash","meta_info":{"Trash":"true"},"children":[{"type":"url","name":"Deleted","url":"https://vivaldi-trash.test/"}]}]}}}')
$html=Join-Path $work 'export.html';$header='<!DOCTYPE NETSCAPE-Bookmark-file-1>'
[IO.File]::WriteAllText($html,($header.PadRight(4095)+[char]0x00e9+"<DL><p><DT><H3>Saved</H3><DL><p><DT><A HREF=`"https://html.test/a`">From HTML</A></DL></DL>"))
function Start-Owned([switch]$Private){
 $data=Join-Path $work ('data-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
 $env:RAIJIN_TEST_IMPORT_ROOT=$fx;$a=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($Private){$a+='--private'}
 $p=Start-Process $NativeExe -ArgumentList $a -PassThru;Remove-Item Env:RAIJIN_TEST_IMPORT_ROOT
 $o=@{p=$p;data=$data};$running.Add($o);for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}};Start-Sleep 1;$o
}
try{
 $o=Start-Owned
 Cmd $o 'import-dialog';$d=$null;for($i=0;$i -lt 40 -and !$d;$i++){$h=[NativeImpSql]::FindWindowW('#32770','Import browser data');if($h -ne 0){$pid2=0;[void][NativeImpSql]::GetWindowThreadProcessId($h,[ref]$pid2);if($pid2 -eq $o.p.Id){$d=$h}};Start-Sleep -Milliseconds 150}
 $sb=New-Object Text.StringBuilder 256;[void][NativeImpSql]::GetWindowTextW([NativeImpSql]::GetDlgItem($d,904),$sb,256)
 $htmlButton=[NativeImpSql]::GetDlgItem($d,903)
 Check 'the bookmarks HTML button is visible and enabled' ($htmlButton -ne 0 -and [NativeImpSql]::IsWindowVisible($htmlButton) -and [NativeImpSql]::IsWindowEnabled($htmlButton)) 'owned import sheet'
 [void][NativeImpSql]::PostMessageW($htmlButton,0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 $picker=[IntPtr]::Zero
 for($i=0;$i -lt 75 -and $picker -eq [IntPtr]::Zero;$i++){
    $candidate=[NativeImpSql]::FindWindowW('#32770','Choose a bookmarks HTML export')
    if($candidate -ne 0){
        $owner=0;[void][NativeImpSql]::GetWindowThreadProcessId($candidate,[ref]$owner)
        if($owner -eq $o.p.Id){$picker=$candidate}
    }
    if($picker -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 120}
 }
 Check 'the bookmarks HTML button opens the native file picker' ($picker -ne 0) 'owned Windows picker'
 [void][NativeImpSql]::PostMessageW($picker,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
 for($i=0;$i -lt 40 -and [NativeImpSql]::IsWindowVisible($picker);$i++){Start-Sleep -Milliseconds 100}
 Check 'canceling the picker returns to the import sheet' (![NativeImpSql]::IsWindowVisible($picker) -and [NativeImpSql]::IsWindowVisible($d)) 'owned dialog state'
 [void][NativeImpSql]::SendMessageW($d,0x0111,[IntPtr]2,[IntPtr]::Zero)
 Check 'the import dialog says which browsers are on this PC' ($sb.ToString() -eq 'Found on this PC: Chrome, Edge, Brave, Vivaldi. Choose the browser to import from.') $sb.ToString()
 Cmd $o 'import:Chrome';$s=Status $o;$lib=Lib $o;$saved=[IO.File]::ReadAllText((Join-Path $o.data native-bookmarks.v1))
 Check 'one click imports Chrome bookmarks (its bar onto the bar) and visible history' ($s -like 'Imported 2 bookmarks and 2 history entries from Chrome*Default. 1 duplicate or unsupported entry was skipped.' -and $lib.bookmarks -eq '2' -and [int]$lib.history -ge 2 -and $saved -match "https://alpha.test/`t\d+`t`tAlpha") $s
 $hist=[IO.File]::ReadAllText((Join-Path $o.data native-history.v1))
 Check 'imported history keeps visit times and leaves hidden pages out' ($hist -match "https://delta.test/`t\d{10}`tDelta" -and $hist -notmatch 'hidden.test') ($hist -split "`n" | Select-Object -First 3) -join ' | '
 Cmd $o 'import:Chrome';$s=Status $o
 Check 'importing again adds nothing' ($s -eq 'Nothing new to import. Everything was already in Raijin.') $s
 Cmd $o 'import:Edge';$s=Status $o;$lib=Lib $o
 Check 'Edge uses the last-used profile; protected bookmarks are never decrypted' ($s -like 'Imported 0 bookmarks and 1 history entry from Edge*Profile 1.*protected*' -and $lib.bookmarks -eq '2') $s
 Cmd $o "import-html:$html";$s=Status $o;$lib=Lib $o
 Check 'a bookmarks HTML export imports its folder even when byte 4096 splits UTF-8' ($s -like 'Imported 1 bookmark and 0 history entries from Bookmarks HTML.*' -and $lib.bookmarks -eq '3') $s
 Cmd $o 'import:Brave';$s=Status $o;$lib=Lib $o
 Check 'one click imports Brave bookmarks and history' ($s -like 'Imported 1 bookmark and 1 history entry from Brave*Default.*' -and $lib.bookmarks -eq '4') $s
 Cmd $o 'import:Vivaldi';$s=Status $o;$lib=Lib $o;$saved=[IO.File]::ReadAllText((Join-Path $o.data native-bookmarks.v1))
 Check 'one click imports Vivaldi bookmarks and leaves its Trash out' ($s -like 'Imported 1 bookmark and 0 history entries from Vivaldi*Default.*' -and $lib.bookmarks -eq '5' -and $saved -notmatch 'vivaldi-trash') $s
 $scratch=Join-Path $o.data 'ImportScratch'
 Check 'history snapshots are removed after reading' (!(Test-Path $scratch) -or @(Get-ChildItem $scratch -Recurse -File).Count -eq 0) 'scratch'
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
 $pv=Start-Owned -Private;Cmd $pv 'import:Chrome';$s=Status $pv
 Check 'private windows do not import' ($s -eq 'Import is available only in a normal Raijin window.') $s
 Stop-NativeFixture $pv.p $pv.data;[void]$pv.p.WaitForExit(15000);[void]$running.Remove($pv)
 Check 'source profiles are unchanged' ((Get-ChildItem $chrome).Count -eq 2 -and (Get-ChildItem $edgeP1).Count -eq 2) 'Bookmarks/History only'
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned fixture profiles only (test-mode root); the real Chrome/Edge profiles of this PC are never read. A source browser writing during the copy and real large profiles are not exercised.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
