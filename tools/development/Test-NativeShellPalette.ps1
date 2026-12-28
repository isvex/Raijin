[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native command palette and Find a tab (0.9.43+): the real modal dialogs, driven with WM_SETTEXT, list-box queries,
# a Down key posted to the owned search box and IDOK/IDCANCEL to the owned dialog (no foreground keystrokes).
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativePalWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativePalWin {
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string l);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-palette-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Prefs($o){Cmd $o 'state';Parse ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Trim())}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Dialog($o,$title){for($i=0;$i -lt 40;$i++){$d=[NativePalWin]::FindWindowW('#32770',$title);if($d -ne 0){$pid2=0;[void][NativePalWin]::GetWindowThreadProcessId($d,[ref]$pid2);if($pid2 -eq $o.p.Id){return $d}};Start-Sleep -Milliseconds 150};throw "Owned dialog '$title' not found."}
function Type-Search($d,$text){[void][NativePalWin]::SendMessageW([NativePalWin]::GetDlgItem($d,501),0x000C,[IntPtr]::Zero,$text);Start-Sleep -Milliseconds 200}
function Count($d){[int][NativePalWin]::SendMessageW([NativePalWin]::GetDlgItem($d,502),0x018B,[IntPtr]::Zero,[IntPtr]::Zero)}
function Current($d){[int][NativePalWin]::SendMessageW([NativePalWin]::GetDlgItem($d,502),0x0188,[IntPtr]::Zero,[IntPtr]::Zero)}
function Button($d,$id){[void][NativePalWin]::SendMessageW($d,0x0111,[IntPtr]$id,[IntPtr]::Zero);Start-Sleep -Milliseconds 600}
$port=Free-Port
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(4);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Palette $path</title><h1>$path</h1>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
try{
 $base="http://127.0.0.1:$port"
 $o=Start-Owned (New-Data)
 Cmd $o "navigate-active:$base/alpha";Start-Sleep 2;[IO.File]::WriteAllText((Join-Path $o.data open.txt),"$base/beta`n$base/gamma`n");Start-Sleep 4
 # Find a tab: filter, Enter selects the match.
 Cmd $o 'palette:tabs';$d=Dialog $o 'Find a tab';$all=Count $d
 Type-Search $d 'alpha';$one=Count $d
 Check 'Find a tab lists every tab and filters by title or address' ($all -eq 3 -and $one -eq 1) "all=$all alpha=$one"
 Type-Search $d '';[void][NativePalWin]::PostMessageW([NativePalWin]::GetDlgItem($d,501),0x0100,[IntPtr]0x28,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
 Check 'Down in the search box moves through the list' ((Current $d) -eq 1) "selection=$(Current $d)"
 Type-Search $d 'alpha';Button $d 1;$t=Tabs $o
 Check 'Enter switches to the matching tab' (![NativePalWin]::IsWindow($d) -and $t[0].active -eq 'true') "active=$((@($t|?{$_.active -eq 'true'}))[0].tab)"
 Cmd $o 'palette:tabs';$d=Dialog $o 'Find a tab';Type-Search $d 'zzzz';$none=Count $d;Button $d 1;$still=[NativePalWin]::IsWindow($d);Button $d 2;$t=Tabs $o
 Check 'no match keeps the dialog open and Escape closes it without switching' ($none -eq 1 -and $still -and ![NativePalWin]::IsWindow($d) -and $t[0].active -eq 'true') "rows=$none open=$still"
 # Command palette: every command listed; runs the chosen one after closing.
 Cmd $o 'palette:commands';$d=Dialog $o 'Commands';$cmds=Count $d
 Type-Search $d 'zoom in';Button $d 1;Start-Sleep 1;$t=Tabs $o
 Check 'the palette lists its commands and runs the first match' ($cmds -eq 40 -and $t[0].zoom -eq '110') "commands=$cmds zoom=$($t[0].zoom)"
 Cmd $o 'palette:commands';$d=Dialog $o 'Commands';Type-Search $d 'tabs on the side';Button $d 1;$p=Prefs $o
 Check 'layout commands apply' ($p.verticalTabs -eq 'true' -and $p.sidebarVisible -eq 'true') "vertical=$($p.verticalTabs)"
 Cmd $o 'palette:commands';$d=Dialog $o 'Commands';Type-Search $d 'find a tab';Button $d 1;$d2=Dialog $o 'Find a tab';$ok=[NativePalWin]::IsWindow($d2);Button $d2 2
 Check 'Find a tab can be opened from the palette' $ok 'dialog shown'
 Cmd $o 'palette:commands';$d=Dialog $o 'Commands';Type-Search $d 'close other';Button $d 1;$t=@(Tabs $o)
 Check 'close other tabs from the palette keeps only the current tab' ($t.Count -eq 1) "tabs=$($t.Count)"
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and a loopback server. The dialogs are driven with WM_SETTEXT, list-box queries, a Down key posted to the owned search box and IDOK/IDCANCEL sent to the owned dialog. Ctrl+Shift+P/A by physical keys and mouse double-click are not driven.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
