[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native new tab and on-demand engine (0.9.73+, ADR 0055), with the product default (no --test-eager-home): the new tab is
# drawn natively and an idle window runs no WebView2 process; typing in the new-tab field creates the web view in the
# background without navigating; Enter there navigates; another new tab adds no renderer; when only new tabs remain the
# engine winds down on its own; a navigation command into a new tab works. Owned window and data, loopback page only;
# input is posted only to the verified owned field.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeNewTabWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeNewTabWin {
 delegate bool Enum(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Enum f, IntPtr l);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, string l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
 public static IntPtr Control(IntPtr root, int id){ IntPtr found=IntPtr.Zero; EnumChildWindows(root,(h,l)=>{ if(GetDlgCtrlID(h)==id){found=h;return false;} return true; },IntPtr.Zero); return found; }
 public static string Cue(IntPtr h){ var sb=new StringBuilder(256); SendText(h,0x1502,(IntPtr)256,sb); return sb.ToString(); }
 public static uint Owner(IntPtr h){ uint p; GetWindowThreadProcessId(h,out p); return p; } }
'@}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
$srv=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(10)
 while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);[void]$r.ReadLine();while($r.ReadLine()){}
  $b=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>owned page</title><p>owned</p>');$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}};$l.Stop()}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-newtab-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($v){Send-NativeCommand $p $data $v;Start-Sleep -Milliseconds 300}
function Tabs{Cmd 'state';,@(Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab='})} # The comma keeps a one-tab list an array
function Field($t,$k){[regex]::Match($t,"(?:^|;)$k=([^;]*)").Groups[1].Value}
function Engine{@(Tree $p.Id|%{Get-Process -Id $_ -ErrorAction Ignore}|?{$_.Name -eq 'msedgewebview2'})}
function Renderers{@(Tree $p.Id|%{Get-CimInstance Win32_Process -Filter "ProcessId=$_" -ErrorAction Ignore}|?{$_.CommandLine -like '*--type=renderer*'}).Count}
function WaitFor([scriptblock]$cond,[int]$seconds){for($i=0;$i -lt $seconds*4;$i++){if(& $cond){return $true};Start-Sleep -Milliseconds 250};[bool](& $cond)}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$h=Wait-Window $p 30
 Start-Sleep 15;$t=Tabs;$tree=Get-TreeStats $p.Id
 Check 'a new window shows the native new tab and runs no browser engine' ($t.Count -eq 1 -and (Field $t[0] 'home') -eq 'true' -and (Field $t[0] 'document') -eq '0' -and $tree.processes -eq 1 -and (Engine).Count -eq 0) "processes=$($tree.processes) MB=$($tree.privateMB) tab=$($t[0])"
 $field=[NativeNewTabWin]::Control($h,2)
 $cue=(Get-Content (Join-Path $data native-cue-state.txt)|?{$_ -like 'home=*'}) -replace '^home=','' # Read in-process: hint text is not marshalled across processes
 Check 'the new tab has a real search field with its hint' ($field -ne 0 -and [NativeNewTabWin]::IsWindowVisible($field) -and [NativeNewTabWin]::Owner($field) -eq $p.Id -and $cue -eq 'Search the web or type a site') "cue=$cue"
 # Typing (WM_CHAR to the owned field) creates the web view in the background; the page stays the native new tab.
 [void][NativeNewTabWin]::PostMessageW($field,0x0102,[IntPtr][int][char]'h',[IntPtr]::Zero)
 $warm=WaitFor {(Engine).Count -gt 0} 20;Start-Sleep 3;$t=Tabs
 Check 'typing starts the engine in the background without leaving the new tab' ($warm -and (Field $t[0] 'home') -eq 'true' -and (Field $t[0] 'document') -eq '0') "engine=$((Engine).Count) tab=$($t[0])"
 # Enter in the field navigates (text set on the owned field, Enter posted to it).
 [void][NativeNewTabWin]::SendMessageW($field,0x000C,[IntPtr]::Zero,"http://127.0.0.1:$port/typed")
 [void][NativeNewTabWin]::PostMessageW($field,0x0100,[IntPtr]0x0D,[IntPtr]::Zero)
 $went=WaitFor {$x=Tabs;(Field $x[0] 'home') -eq 'false' -and (Field $x[0] 'document') -ne '0' -and (Field $x[0] 'loading') -eq 'false'} 20
 Check 'Enter in the new-tab field opens the page' ($went -and ![NativeNewTabWin]::IsWindowVisible($field)) "tab=$((Tabs)[0])"
 # Another new tab: native page again, no extra renderer.
 $before=Renderers;Cmd 'new-tab';Start-Sleep 4;$t=Tabs;$after=Renderers
 Check 'another new tab is native and adds no renderer' ($t.Count -eq 2 -and (Field $t[1] 'home') -eq 'true' -and (Field $t[1] 'active') -eq 'true' -and $after -le $before -and [NativeNewTabWin]::IsWindowVisible($field)) "renderers $before -> $after"
 # A navigation command into a new tab (as a link or the address bar) starts its web view and loads.
 Cmd "navigate-active:http://127.0.0.1:$port/second";$went=WaitFor {$x=Tabs;(Field $x[1] 'home') -eq 'false' -and (Field $x[1] 'document') -ne '0' -and (Field $x[1] 'loading') -eq 'false'} 20
 Check 'a navigation into a new tab loads it' $went "tab=$((Tabs)[1])"
 # Only new tabs left: the engine winds down by itself.
 Cmd 'new-tab';Cmd 'close:1';Cmd 'close:0';$t=Tabs
 $down=WaitFor {(Engine).Count -eq 0} 60;$tree=Get-TreeStats $p.Id
 Check 'with only new tabs open the engine winds down' ($t.Count -eq 1 -and (Field $t[0] 'home') -eq 'true' -and $down) "processes=$($tree.processes) MB=$($tree.privateMB)"
 # And starts again on the next navigation.
 Cmd "navigate-active:http://127.0.0.1:$port/again";$went=WaitFor {$x=Tabs;(Field $x[0] 'document') -ne '0' -and (Field $x[0] 'loading') -eq 'false'} 30
 Check 'the engine starts again for the next page' $went "tab=$((Tabs)[0])"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p){Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)};Stop-Job $srv;Remove-Job $srv
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned window/data, product default (no --test-eager-home), loopback pages; input posted only to the verified owned new-tab field.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
