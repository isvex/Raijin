[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native first-run welcome (seven pages, the WPF welcome's design; ADR 0060) with its import step, driven through the real window (test-only --test-welcome;
# buttons pressed with BM_CLICK on the owned dialog, never global input). Owned fixture profiles stand in for Chrome
# (RAIJIN_TEST_IMPORT_ROOT, honoured in test mode only); Edge is absent. Never reads the person's real profiles.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeWelcomeWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeWelcomeWin {
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 public static string Text(IntPtr h){ var sb=new StringBuilder(4096); SendText(h,0x000D,(IntPtr)4096,sb); return sb.ToString(); }
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_open_v2(byte[] path, out IntPtr db, int flags, IntPtr vfs);
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_exec(IntPtr db, byte[] sql, IntPtr cb, IntPtr arg, IntPtr err);
 [DllImport("winsqlite3.dll", CallingConvention=CallingConvention.Cdecl)] static extern int sqlite3_close(IntPtr db);
 public static void Sql(string path, string sql){ IntPtr db; if(sqlite3_open_v2(Encoding.UTF8.GetBytes(path+"\0"),out db,6,IntPtr.Zero)!=0) throw new Exception("open"); try{ if(sqlite3_exec(db,Encoding.UTF8.GetBytes(sql+"\0"),IntPtr.Zero,IntPtr.Zero,IntPtr.Zero)!=0) throw new Exception("exec"); } finally { sqlite3_close(db); } } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new();$old=$env:RAIJIN_TEST_IMPORT_ROOT
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Owned($title,$p){for($i=0;$i -lt 80;$i++){$h=[NativeWelcomeWin]::FindWindowW('#32770',$title);if($h -ne 0){$id=0;[void][NativeWelcomeWin]::GetWindowThreadProcessId($h,[ref]$id);if($id -eq $p.Id){Start-Sleep -Milliseconds 300;return $h}};Start-Sleep -Milliseconds 150};throw "Owned dialog not found: $title"}
function Click($d,$id){[void][NativeWelcomeWin]::SendMessageW([NativeWelcomeWin]::GetDlgItem($d,$id),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 200}
function Welcome($p){for($i=0;$i -lt 80;$i++){$h=[NativeWelcomeWin]::FindWindowW('RaijinWelcome','Welcome to Raijin');if($h -ne 0){$id=0;[void][NativeWelcomeWin]::GetWindowThreadProcessId($h,[ref]$id);if($id -eq $p.Id){Start-Sleep -Milliseconds 500;return $h}};Start-Sleep -Milliseconds 150};throw 'Owned welcome not found.'}
function Label($d,$id){[NativeWelcomeWin]::Text([NativeWelcomeWin]::GetDlgItem($d,$id))}
function Shown($d,$id){[NativeWelcomeWin]::IsWindowVisible([NativeWelcomeWin]::GetDlgItem($d,$id))}
function Next($d){Click $d 11}
function Checked($d,$id){[int64][NativeWelcomeWin]::SendMessageW([NativeWelcomeWin]::GetDlgItem($d,$id),0x00F0,[IntPtr]::Zero,[IntPtr]::Zero) -eq 1}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Lib($o){Cmd $o 'state';$m=@{};foreach($pair in ((Get-Content (Join-Path $o.data native-library-state.txt))[0] -split ';')){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
# LOCALAPPDATA is pointed at the fixtures too: a normal build ignores RAIJIN_TEST_IMPORT_ROOT and looks for browsers under LOCALAPPDATA, so this
# keeps every build away from the person's real Chrome/Edge profiles (a normal-build run once listed the real Edge; nothing was imported).
function Launch($data){$env:RAIJIN_TEST_IMPORT_ROOT=$fx;$realLocal=$env:LOCALAPPDATA;$env:LOCALAPPDATA=$fx;try{$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-welcome') -PassThru}finally{$env:LOCALAPPDATA=$realLocal;$env:RAIJIN_TEST_IMPORT_ROOT=$old};$o=@{p=$p;data=$data};$running.Add($o);$o}
function Ready($o){for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state';return}catch{}};throw 'Owned window not ready.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-welcome-'+[guid]::NewGuid().ToString('N'));$fx=Join-Path $work 'profiles';$chrome=Join-Path $fx 'Google\Chrome\User Data\Default';[void][IO.Directory]::CreateDirectory($chrome)
[IO.File]::WriteAllText((Join-Path $chrome 'Bookmarks'),'{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"Alpha","url":"https://alpha.test/"},{"type":"url","name":"Beta","url":"https://beta.test/"}]}}}')
$t=(([DateTime]::UtcNow.AddHours(-2).ToFileTimeUtc())/10)
[NativeWelcomeWin]::Sql((Join-Path $chrome 'History'),"CREATE TABLE urls(id INTEGER PRIMARY KEY,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER,typed_count INTEGER,last_visit_time INTEGER,hidden INTEGER DEFAULT 0);INSERT INTO urls(url,title,last_visit_time,hidden) VALUES('https://gamma.test/','Gamma',$t,0);")
try{
 # Seven pages: welcome, theme, tabs, website dark mode, search, import, done.
 $data=Join-Path $work 'chosen';[void][IO.Directory]::CreateDirectory($data);$o=Launch $data;$w=Welcome $o.p
 Check 'the welcome offers immediate browsing or optional customization' ((Shown $w 11) -and (Label $w 11) -eq 'Customize setup' -and !(Shown $w 10) -and (Shown $w 12) -and (Label $w 12) -eq 'Start browsing') "customize=$(Label $w 11) browse=$(Label $w 12)"
 Next $w
 Check 'page 2 offers all ten themes (Charge selected), Back and Next' ((Label $w 100) -eq 'Charge theme, selected' -and (Label $w 101) -eq 'Thunder theme' -and (Label $w 102) -eq 'Raijū theme' -and (Label $w 103) -eq 'Arashi theme' -and (Label $w 104) -eq 'Inazuma theme' -and (Label $w 105) -eq 'Oni theme' -and (Label $w 106) -eq 'Cloud theme' -and (Label $w 107) -eq 'Fūjin theme' -and (Label $w 108) -eq 'Washi theme' -and (Label $w 109) -eq 'Sakura theme' -and (Shown $w 109) -and (Shown $w 103) -and (Shown $w 104) -and (Shown $w 10) -and (Label $w 11) -eq 'Next') "$(Label $w 100) | $(Label $w 103) | $(Label $w 104)"
 foreach($choice in 103,104){Click $w $choice;Check "theme $choice selects and survives forward/back navigation" ((Label $w $choice).EndsWith(', selected')) (Label $w $choice);Next $w;Click $w 10;Check "theme $choice remains selected after returning" ((Label $w $choice).EndsWith(', selected')) (Label $w $choice)}
 Click $w 109
 Check 'choosing Sakura selects it (and recolours the welcome)' ((Label $w 109) -eq 'Sakura theme, selected' -and (Label $w 100) -eq 'Charge theme') (Label $w 109)
 Click $w 100;Next $w
 Check 'page 3 offers vertical tabs (selected, as in WPF) and horizontal tabs' ((Label $w 110) -eq 'Vertical tabs, selected' -and (Label $w 111) -eq 'Horizontal tabs') "$(Label $w 110) | $(Label $w 111)"
 Click $w 111
 Check 'choosing horizontal tabs selects it' ((Label $w 111) -eq 'Horizontal tabs, selected' -and (Label $w 110) -eq 'Vertical tabs') (Label $w 111)
 Next $w
 Check 'page 4 offers dark websites and original colors' ((Label $w 120) -like 'Dark websites*' -and (Label $w 121) -like 'Original colors*') "$(Label $w 120) | $(Label $w 121)"
 Click $w 121;Next $w
 Check 'page 5 lists the five search engines with Google selected' ((Label $w 130) -eq 'Google, selected' -and (Label $w 131) -eq 'DuckDuckGo' -and (Label $w 134) -eq 'Bing') "$(Label $w 130) | $(Label $w 134)"
 Click $w 132;Next $w
 Check 'page 6 offers only the browser found on this PC (Chrome), not chosen, with no options expander' ((Label $w 140) -eq 'Import from Chrome' -and (Shown $w 140) -and !(Shown $w 141) -and !(Shown $w 142) -and !(Shown $w 143) -and !(Shown $w 150)) "$(Label $w 140) | edge=$(Shown $w 141) | more=$(Shown $w 150)"
 Click $w 141
 Check 'a browser that is not on this PC cannot be chosen' (!(Shown $w 141) -and !(Label $w 141).EndsWith(', selected')) "edge shown=$(Shown $w 141) label=$(Label $w 141)"
 Click $w 140
 Check 'choosing Chrome (found) selects it' ((Label $w 140) -eq 'Import from Chrome, selected') (Label $w 140)
 Next $w
 Check 'the last page has Back and Start browsing, and no Next' ((Shown $w 12) -and (Label $w 12) -eq 'Start browsing' -and !(Shown $w 11) -and (Shown $w 10)) "finish=$(Label $w 12)"
 Click $w 10
 Check 'Back returns to the import page with the choice kept' ((Label $w 140) -eq 'Import from Chrome, selected' -and (Shown $w 11)) (Label $w 140)
 Next $w;Click $w 12
 $d=Owned 'Import browser data' $o.p;$status='';for($i=0;$i -lt 60;$i++){$status=[NativeWelcomeWin]::Text([NativeWelcomeWin]::GetDlgItem($d,904));if($status -like 'Imported*'){break};Start-Sleep -Milliseconds 250}
 Check 'choosing Chrome imports after the window opens and the Import dialog shows the result' ($status -like 'Imported 2 bookmarks and 1 history entry from Chrome*') $status;for($i=0;$i -lt 40 -and [NativeWelcomeWin]::FindWindowW('#32770','Import browser data') -ne 0;$i++){Click $d 2;Start-Sleep -Milliseconds 300} # The Close button may still be disabled while the import settles
 Ready $o;$l=Lib $o
 $prefs=Get-Content (Join-Path $data native-preferences.v1) -Raw -ErrorAction SilentlyContinue
 Check 'the imported bookmarks and history are in Raijin and every choice was saved' ([int]$l.bookmarks -eq 2 -and [int]$l.history -ge 1 -and $prefs -match 'searchEngine=Brave Search' -and $prefs -match 'verticalTabs=false' -and $prefs -match 'websiteMode=Light') ($l|ConvertTo-Json -Compress)
 Stop-NativeFixture $o.p $data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
 $o=Launch $data;Ready $o
 Check 'the welcome appears only once' ([NativeWelcomeWin]::FindWindowW('RaijinWelcome','Welcome to Raijin') -eq 0) 'second launch went straight to the window'
 Stop-NativeFixture $o.p $data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
 # Not now: nothing is read or imported.
 $data=Join-Path $work 'notnow';[void][IO.Directory]::CreateDirectory($data);$o=Launch $data;$w=Welcome $o.p;Click $w 13;Ready $o;Start-Sleep 1;$l=Lib $o
 Check 'closing the welcome with X imports nothing and opens no Import dialog' ([int]$l.bookmarks -eq 0 -and [int]$l.history -eq 0 -and [NativeWelcomeWin]::FindWindowW('#32770','Import browser data') -eq 0) ($l|ConvertTo-Json -Compress)
 Stop-NativeFixture $o.p $data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
 $data=Join-Path $work 'browse-direct';[void][IO.Directory]::CreateDirectory($data);$o=Launch $data;$w=Welcome $o.p;Click $w 12;Ready $o;$l=Lib $o
 Check 'Start browsing opens the browser without importing anything' ([int]$l.bookmarks -eq 0 -and [int]$l.history -eq 0 -and [NativeWelcomeWin]::FindWindowW('#32770','Import browser data') -eq 0) ($l|ConvertTo-Json -Compress)
 Stop-NativeFixture $o.p $data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){$h=[NativeWelcomeWin]::FindWindowW('RaijinWelcome','Welcome to Raijin');if($h -ne 0){Click $h 13};Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)};$env:RAIJIN_TEST_IMPORT_ROOT=$old
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/dialogs and owned fixture Chrome profile; real welcome and Import dialogs driven with BM_CLICK (no global input); test-only --test-welcome. Screen-reader speech and the theme preview colours are not verified.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
