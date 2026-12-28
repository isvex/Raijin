[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native extension install review (0.9.55+): the real review dialog (no fixture approval) for an owned unpacked MV3
# fixture. Checks the requested access is shown, Cancel is the default and focused control, Enter and Escape decline
# (keys posted only to the owned dialog, never sent as global input), and only Install proceeds. Owned windows/data.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeReviewWin2' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeReviewWin2 {
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 public static string Text(IntPtr h){ var sb=new StringBuilder(16384); SendText(h,0x000D,(IntPtr)16384,sb); return sb.ToString(); }
 [StructLayout(LayoutKind.Sequential)] public struct GUITHREADINFO { public int cbSize; public int flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public int l,t,r,b; }
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint thread, ref GUITHREADINFO info);
 public static IntPtr Focus(IntPtr window){ uint pid; var t=GetWindowThreadProcessId(window,out pid); var i=new GUITHREADINFO{cbSize=Marshal.SizeOf(typeof(GUITHREADINFO))}; return GetGUIThreadInfo(t,ref i)?i.hwndFocus:IntPtr.Zero; } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Ext($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-extensions-state.txt));@{status=($l[0] -replace '^status=','');exts=@($l|?{$_ -match '^ext=' -and $_ -match ';bundled=false;'}|%{Parse $_})}}
function Review($o){for($i=0;$i -lt 40;$i++){$h=[NativeReviewWin2]::FindWindowW('#32770','Add extension');if($h -ne 0){$pid2=0;[void][NativeReviewWin2]::GetWindowThreadProcessId($h,[ref]$pid2);if($pid2 -eq $o.p.Id){Start-Sleep -Milliseconds 300;return $h}};Start-Sleep -Milliseconds 150};throw 'Owned review dialog not found.'}
function Gone($h){for($i=0;$i -lt 30 -and [NativeReviewWin2]::IsWindow($h);$i++){Start-Sleep -Milliseconds 100};![NativeReviewWin2]::IsWindow($h)}
function Ensure-DialogForeground($h){for($i=0;$i -lt 10 -and [NativeReviewWin2]::GetForegroundWindow() -ne $h;$i++){$fg=[uint32]0;$t=[W.F]::GetWindowThreadProcessId([W.U]::GetForegroundWindow(),[ref]$fg);$me=[W.F]::GetCurrentThreadId();[void][W.F]::AttachThreadInput($me,$t,$true);[void][W.F]::SetForegroundWindow($h);[void][W.F]::AttachThreadInput($me,$t,$false);Start-Sleep -Milliseconds 300}} # bounded; the check below still refuses to post keys unless the owned dialog is foreground
function Key($h,$vk){Ensure-DialogForeground $h;if([NativeReviewWin2]::GetForegroundWindow() -ne $h){throw 'Owned install-review dialog is not foreground; no key message was posted.'};$f=[NativeReviewWin2]::Focus($h);[void][NativeReviewWin2]::PostMessageW($f,0x0100,[IntPtr]$vk,[IntPtr]::Zero);[void][NativeReviewWin2]::PostMessageW($f,0x0101,[IntPtr]$vk,[IntPtr]::Zero)}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-review-'+[guid]::NewGuid().ToString('N'));$ext=Join-Path $work 'fixture-ext';[void][IO.Directory]::CreateDirectory($ext)
[IO.File]::WriteAllText((Join-Path $ext 'manifest.json'),'{"manifest_version":3,"name":"Raijin Review Ext","version":"1.0","permissions":["storage"],"host_permissions":["https://*/*"],"content_scripts":[{"matches":["https://example.test/*"],"js":["c.js"]}]}')
[IO.File]::WriteAllText((Join-Path $ext 'c.js'),'void 0;')
try{
 $data=Join-Path $work 'data';[void][IO.Directory]::CreateDirectory($data)
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}};Start-Sleep 3
 Cmd $o "ext-add-review:$ext";$d=Review $o
 # Edge-style flyout (0.10.132+): the heading names the extension, the body words the access as Edge does; Details shows every declared entry.
 $head=[NativeReviewWin2]::Text([NativeReviewWin2]::GetDlgItem($d,100));$text=[NativeReviewWin2]::Text([NativeReviewWin2]::GetDlgItem($d,101))
 Check 'the flyout names the extension and words its access plainly' ($head -eq "Add $([char]0x201C)Raijin Review Ext$([char]0x201D) to Raijin?" -and $text -like 'It can:*' -and $text -like '*Read and change all your data on all websites*') "$head | $($text.Substring(0,[Math]::Min(160,$text.Length)))"
 $def=[int64][NativeReviewWin2]::SendMessageW($d,0x0400,[IntPtr]::Zero,[IntPtr]::Zero);$focus=[NativeReviewWin2]::Focus($d)
 Check 'Cancel is the default and focused button' ((($def -band 0xFFFF) -eq 2) -and $focus -eq [NativeReviewWin2]::GetDlgItem($d,2)) "default=$($def -band 0xFFFF) focusIsCancel=$($focus -eq [NativeReviewWin2]::GetDlgItem($d,2))"
 Key $d 0x0D;$closed=Gone $d;Start-Sleep -Milliseconds 500;$e=Ext $o
 Check 'Enter declines and installs nothing' ($closed -and $e.exts.Count -eq 0 -and $e.status -eq 'Nothing was installed.') "closed=$closed count=$($e.exts.Count) status=$($e.status)"
 Cmd $o "ext-add-review:$ext";$d=Review $o;Key $d 0x1B;$closed=Gone $d;Start-Sleep -Milliseconds 500;$e=Ext $o
 Check 'Escape declines and installs nothing' ($closed -and $e.exts.Count -eq 0) "closed=$closed count=$($e.exts.Count)"
 Cmd $o "ext-add-review:$ext";$d=Review $o;[void][NativeReviewWin2]::PostMessageW($d,0x0111,[IntPtr]103,[NativeReviewWin2]::GetDlgItem($d,103));$closed=Gone $d;Start-Sleep -Milliseconds 500;$e=Ext $o
 Check 'the close button declines and installs nothing' ($closed -and $e.exts.Count -eq 0) "closed=$closed count=$($e.exts.Count)"
 $copies=@(Get-ChildItem (Join-Path $data Extensions) -Directory -Filter 'user-*' -ErrorAction SilentlyContinue)
 Check 'a declined review leaves no copy behind' ($copies.Count -eq 0) "copies=$($copies.Count)"
 Cmd $o "ext-add-review:$ext";$d=Review $o
 # Details swaps in every declared entry; installing still takes Add extension.
 [void][NativeReviewWin2]::SendMessageW([NativeReviewWin2]::GetDlgItem($d,963),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300;$text=[NativeReviewWin2]::Text([NativeReviewWin2]::GetDlgItem($d,101))
 Check 'Details shows the requested permissions and site access' ($text -like 'Install Raijin Review Ext into Raijin?*' -and $text -like "*$([char]0x2022) storage*" -and $text -like '*https://`*/`**' -and $text -like '*https://example.test/`**') ($text.Substring(0,[Math]::Min(160,$text.Length)))
 [void][NativeReviewWin2]::SendMessageW([NativeReviewWin2]::GetDlgItem($d,962),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);$closed=Gone $d

 for($i=0;$i -lt 40;$i++){$e=Ext $o;if($e.exts.Count -ge 1){break};Start-Sleep -Milliseconds 250}
 Check 'only Install proceeds' ($closed -and $e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'true') "count=$($e.exts.Count) status=$($e.status)"
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned window/dialog and owned fixture extension. Keys are posted to the owned dialog''s focused control (not global input); Install is pressed with BM_CLICK. The Store path uses the same dialog but its foreground-only eligibility is not driven here. Screen-reader speech is not verified.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
