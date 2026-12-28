[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output, [string]$FaultExe) # FaultExe: a --features fault-injection build; needed only for the deterministic seam cases
# Archived-session recovery ("Reopen previous tabs") on OWNED instances only (owned user-data-dir, loopback fixtures; nothing is typed or clicked
# with the mouse: the dialogs are driven with window messages to their own controls). Cases:
#  1. Deterministic seam: --test-fault=browser-before-controller raises the browser failure with the environment ready and NO controller created.
#     No page loads, the shell survives, the session is preserved and the marker kept.
#  2. The next launch archives it, opens one fresh tab and never restores it by itself; the dialog lists the archive; Cancel changes nothing;
#     a partial choice opens only those tabs and keeps the archive; choosing every tab retires it (rename, same bytes) once the session is saved.
#  3. Malformed archives: a newer damaged archive is skipped and kept; only damaged archives gives a clear message and keeps the files.
#  4. A failure while retiring (archive file locked): the tabs still open, the archive stays offered, nothing is lost.
#  5. Another failure during recovery (browser killed after reopening): the shell survives; a later failed restore archives the session again
#     instead of looping, and the dialog offers those tabs again.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;using System.Text;using System.Collections.Generic;
public static class RecDlg{
 delegate bool Enum(IntPtr h,IntPtr l);
 [StructLayout(LayoutKind.Sequential)] public struct RC{public int L,T,R,B;}
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RC r);
 [DllImport("user32.dll")]public static extern int GetWindowLongW(IntPtr h,int i);
 [StructLayout(LayoutKind.Sequential)] public struct GTI{public int cb,flags;public IntPtr active,focus,capture,menu,move,caret;public RC rc;}
 [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint tid,ref GTI g);
 public static IntPtr Focus(IntPtr dlg){uint p;uint t=GetWindowThreadProcessId(dlg,out p);var g=new GTI();g.cb=Marshal.SizeOf(g);GetGUIThreadInfo(t,ref g);return g.focus;}
 [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid iid,[MarshalAs(UnmanagedType.IDispatch)] out object o);
 public static string Text(IntPtr h){var t=new StringBuilder(1024);GetWindowTextW(h,t,1024);return t.ToString();}
 public static IntPtr Find(int pid,string title){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);if(p==pid&&c.ToString()=="#32770"&&Text(h)==title){f=h;return false;}return true;},IntPtr.Zero);return f;}
 public static int Count(int pid,string title){int n=0;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);if(p==pid&&c.ToString()=="#32770"&&Text(h)==title)n++;return true;},IntPtr.Zero);return n;}
 public static string Titles(int pid){var s=new List<string>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);if(p==pid&&c.ToString()=="#32770")s.Add(Text(h));return true;},IntPtr.Zero);return string.Join("|",s);}
 public static string Children(IntPtr dlg){var s=new List<string>();EnumChildWindows(dlg,(h,l)=>{var c=new StringBuilder(64);GetClassNameW(h,c,64);s.Add(c.ToString()+":"+(GetWindowLongW(h,-16)&0x10000)+":"+Text(h));return true;},IntPtr.Zero);return string.Join("|",s);}
}
"@
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-session-recovery-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$requests = Join-Path $root requests.txt; New-Item -ItemType File -Path $requests | Out-Null
$probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $probe.Start(); $port = $probe.LocalEndpoint.Port; $probe.Stop()
$server = Start-Job -ArgumentList $port,$requests -ScriptBlock {
    param($port, $requests)
    $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port); $l.Start()
    try { while ($true) {
        if (!$l.Pending()) { Start-Sleep -Milliseconds 20; continue }
        $c = $l.AcceptTcpClient();$c.ReceiveTimeout=1000
        try { $s = $c.GetStream(); $s.ReadTimeout = 2000; $r = [IO.StreamReader]::new($s); $line = $r.ReadLine(); while ($r.ReadLine()) {}
            if ($line -notmatch '^GET (/[-a-z0-9]+) HTTP/') { continue }
            for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($requests,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(($Matches[1])+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}}
            $b = [Text.Encoding]::UTF8.GetBytes("<title>recovery fixture $($Matches[1])</title><h1>OK</h1>")
            $h = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n")
            $s.Write($h, 0, $h.Length); $s.Write($b, 0, $b.Length)
        } catch {} finally { $c.Dispose() } }
    } finally { $l.Stop() }
}
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null; $data = $null; $lock = $null
$base = "http://127.0.0.1:$port"
$title = 'Reopen previous tabs'
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
function Count($path) { @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_ -eq $path }).Count }
function Wait-Count($path, $above, $seconds = 15) { for ($i = 0; $i -lt $seconds * 10; $i++) { if ((Count $path) -gt $above) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Session-Text($tag, $count) { $rows = (0..($count - 1) | ForEach-Object { "tab`t0`t$base/$tag-t$_`tTab $_" }) -join "`n"; "RaijinNativeSession=1`nactive`t0`n$rows`n" }
function New-Profile($tag, $count) { $d = Join-Path $root ([guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($d); if ($count -gt 0) { [IO.File]::WriteAllText((Join-Path $d native-session.v1), (Session-Text $tag $count)) }; $d }
function Launch($extra = @(), $exe = $NativeExe) { $a = @('--data-dir', ('"' + $data + '"'), '--test-open-file') + $extra; $p = Start-Process -FilePath $exe -ArgumentList $a -PassThru; if ((Wait-Window $p 20) -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }; $p }
function State-Lines($prefix) { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; @(Get-Content (Join-Path $data native-state.txt) | Where-Object { $_ -match $prefix }) }
function Tabs() { (State-Lines '^tab=').Count }
function Failure-State() { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; (Get-Content (Join-Path $data native-tools-state.txt) | Where-Object { $_ -match '^browserFailure=' }) }
function Close-Window() { $id = $process.Id; [void]$process.CloseMainWindow(); [void]$process.WaitForExit(15000); if (!$process.HasExited) { $bx = [RecDlg]::Find($id, 'Raijin'); $script:closeDiag = "open dialogs: [$([RecDlg]::Titles($id))] body: [$(if ($bx -ne [IntPtr]::Zero) { [RecDlg]::Text([RecDlg]::GetDlgItem($bx, 0xFFFF)) })]"; Stop-NativeFixture $process $data; return $false }; $true }
function Archives($kind = 'recovered') { @(Get-ChildItem -LiteralPath $data -Filter "native-session-$kind-*.v1") }
# A dialog is found by title as soon as its window exists, before WM_INITDIALOG has filled it; a person can only act once it is shown,
# so wait for it to be visible (2026-11-17: clicks that arrived during initialization selected nothing in an empty list).
$script:earlyFinds = 0
function Wait-Dialog($t, $seconds = 10) { $h = [IntPtr]::Zero; for ($i = 0; $i -lt $seconds * 10; $i++) { $h = [RecDlg]::Find($process.Id, $t); if ($h -ne [IntPtr]::Zero) { if ([RecDlg]::IsWindowVisible($h)) { break }; $script:earlyFinds++ }; Start-Sleep -Milliseconds 100 }; if ($h -ne [IntPtr]::Zero -and ![RecDlg]::IsWindowVisible($h)) { return [IntPtr]::Zero }; $h }
function Wait-Gone($t, $seconds = 10) { for ($i = 0; $i -lt $seconds * 10; $i++) { if ([RecDlg]::Count($process.Id, $t) -eq 0) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Click($dlg, $id) { [void][RecDlg]::SendMessageW([RecDlg]::GetDlgItem($dlg, $id), 0xF5, [IntPtr]::Zero, [IntPtr]::Zero) }
function Pick($dlg, [int[]]$items) { $list = [RecDlg]::GetDlgItem($dlg, 502); foreach ($i in $items) { [void][RecDlg]::SendMessageW($list, 0x185, [IntPtr]1, [IntPtr]$i) }; [void][RecDlg]::SendMessageW($dlg, 0x111, [IntPtr](502 -bor (1 -shl 16)), $list) } # LB_SETSEL, then LBN_SELCHANGE as a click would send
function Open-Dialog() { Send-NativeCommand $process $data 'recover-tabs'; Wait-Dialog $title }
# A one-button MessageBox's OK carries id 2 (IDCANCEL).
function Dismiss-Box($text) { $b = Wait-Dialog 'Raijin'; if ($b -eq [IntPtr]::Zero) { return $null }; $bodyCtl = [RecDlg]::GetDlgItem($b, 0xFFFF); if ($bodyCtl -eq [IntPtr]::Zero) { $bodyCtl = [RecDlg]::GetDlgItem($b, 101) }; $body = [RecDlg]::Text($bodyCtl); for ($try = 0; $try -lt 3; $try++) { Click $b 1; Click $b 2; if (Wait-Gone 'Raijin' 2) { break } } ; $script:boxGone = Wait-Gone 'Raijin' 1; $body }
function Session-Has($needle, $seconds = 20) { for ($i = 0; $i -lt $seconds * 5; $i++) { $t = Get-Content -LiteralPath (Join-Path $data native-session.v1) -Raw -ErrorAction SilentlyContinue; if ($t -and $t.Contains($needle)) { return $true }; Start-Sleep -Milliseconds 200 }; $false }
try {
    # 1. The deterministic boundary: failure with the environment ready and no controller created.
    if ($FaultExe) {
        $data = New-Profile 'a' 3; $original = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
        $process = Launch @('--test-fault=browser-before-controller') $FaultExe; Start-Sleep -Seconds 5; $process.Refresh()
        Check '1: the shell survives a browser failure raised before any controller exists' (!$process.HasExited -and $process.Responding) "exited=$($process.HasExited)"
        $fs = Failure-State
        Check '1: the failure is handled and no browser process was ever adopted (no controller existed)' ($fs -match '^browserFailure=handled;browserPid=0$') $fs
        Check '1: no tab loaded anything (the failure came before the first controller)' ((Count '/a-t0') + (Count '/a-t1') + (Count '/a-t2') -eq 0) "requests=$((Get-Content $requests -ErrorAction SilentlyContinue) -join ',')"
        Check '1: closing completes' (Close-Window) 'closed'
        Check '1: the original session is preserved byte for byte and the restore marker is kept' (([IO.File]::ReadAllText((Join-Path $data native-session.v1)) -ceq $original) -and (Test-Path (Join-Path $data native-session-restoring))) 'session and marker'
    } else {
        $data = New-Profile 'a' 3; $original = [IO.File]::ReadAllText((Join-Path $data native-session.v1)); [IO.File]::WriteAllText((Join-Path $data native-session-restoring), '')
        $checks.Add(@{ name = 'SKIPPED 1 (deterministic seam): no -FaultExe; the interrupted restore is seeded with the restore marker instead'; success = $true; value = 'seeded' })
    }
    # 2. Next launch: quarantined, never restored by itself; explicit recovery.
    $process = Launch; Start-Sleep -Seconds 2
    Check '2: the next launch opens one fresh tab (the quarantined session is not restored)' ((Tabs) -eq 1 -and (Count '/a-t0') -eq 0) "tabs=$(Tabs) t0=$(Count '/a-t0')"
    Check '2: the original is archived once and the marker cleared' ((Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $original -and !(Test-Path (Join-Path $data native-session-restoring))) "archives=$((Archives).Count)"
    $archiveName = (Archives)[0].Name
    $dlg = Open-Dialog
    Check '2: the Reopen previous tabs dialog opens' ($dlg -ne [IntPtr]::Zero) 'dialog'
    Check '2: it lists every archived tab' ([RecDlg]::SendMessageW([RecDlg]::GetDlgItem($dlg, 502), 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 3) 'list count'
    Check '2: nothing is chosen for the user: Open selected starts disabled' (![RecDlg]::IsWindowEnabled([RecDlg]::GetDlgItem($dlg, 1))) 'disabled'
    $rc = New-Object RecDlg+RC; [void][RecDlg]::GetWindowRect($dlg, [ref]$rc); $wa = [Windows.Forms.Screen]::FromHandle($dlg).WorkingArea
    Check '2: the dialog is entirely inside the monitor work area' ($rc.L -ge $wa.Left -and $rc.T -ge $wa.Top -and $rc.R -le $wa.Right -and $rc.B -le $wa.Bottom) "rect=$($rc.L),$($rc.T),$($rc.R),$($rc.B) work=$($wa.Left),$($wa.Top),$($wa.Right),$($wa.Bottom)"
    $kids = [RecDlg]::Children($dlg)
    Check '2: keyboard order: list, Select all, Open selected, Cancel are tab stops in that order, with text names' ($kids -match 'ListBox:65536:Archived tabs\|Button:65536:Select all\|Button:65536:Open selected\|Button:65536:Cancel') $kids
    $list = [RecDlg]::GetDlgItem($dlg, 502)
    Check '2: keyboard focus starts on the list, with a caret item (programmatic: the dialog thread reports it; visible rendering is not judged)' (([RecDlg]::Focus($dlg) -eq $list) -and ([RecDlg]::SendMessageW($list, 0x19F, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 0)) "focus=$([RecDlg]::Focus($dlg)) list=$list"
    foreach ($m in @(@(0x100, 0x20, 0), @(0x102, 0x20, 0), @(0x101, 0x20, 0))) { [void][RecDlg]::SendMessageW($list, [uint32]$m[0], [IntPtr]$m[1], [IntPtr]$m[2]) } # Space delivered to the list box window (key messages; no input is injected)
    Check '2: the Space key toggles the focused tab and enables Open selected' (([RecDlg]::SendMessageW($list, 0x187, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -gt 0) -and [RecDlg]::IsWindowEnabled([RecDlg]::GetDlgItem($dlg, 1))) 'item 0 selected'
    [void][RecDlg]::SendMessageW($list, 0x185, [IntPtr]0, [IntPtr]::Zero); [void][RecDlg]::SendMessageW($dlg, 0x111, [IntPtr](502 -bor (1 -shl 16)), $list)
    $def = [RecDlg]::SendMessageW($dlg, 0x400, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
    Check '2: Enter runs Open selected (it is the default button)' ((($def -shr 16) -eq 0x534B) -and (($def -band 0xFFFF) -eq 1)) ("DM_GETDEFID=0x{0:X}" -f $def)
    $ae = [Windows.Automation.AutomationElement]::FromHandle($dlg)
    # UI Automation reports these classic controls (and a system MessageBox) as Pane in this environment, so accessible names and window
    # classes are what is checked, through UI Automation and, separately, through MSAA (oleacc) for the list box.
    $names = @($ae.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.ClassName + '=' + $_.Current.Name })
    Check '2: UI Automation sees the three buttons by name, the NAMED list box, and the explanatory text' (($names -contains 'Button=Select all') -and ($names -contains 'Button=Open selected') -and ($names -contains 'Button=Cancel') -and ($names -contains 'ListBox=Archived tabs') -and (@($names | Where-Object { $_ -like 'Static=These tabs were kept*' }).Count -eq 1)) ($names -join '; ')
    $iid = [Guid]'618736e0-3c3d-11cf-810c-00aa00389b71'; $acc = $null
    $hr = [RecDlg]::AccessibleObjectFromWindow([RecDlg]::GetDlgItem($dlg, 502), [uint32]4294967292, [ref]$iid, [ref]$acc)
    Check '2: MSAA exposes the list box as a list named Archived tabs' (($hr -eq 0) -and ($acc.accRole(0) -eq 33) -and ($acc.accName(0) -eq 'Archived tabs')) "hr=$hr role=$($acc.accRole(0)) name=$($acc.accName(0))"
    Click $dlg 2
    Check '2: Cancel closes the dialog' (Wait-Gone $title) 'closed'
    Check '2: Cancel changed nothing (tabs, archive, no page loads)' ((Tabs) -eq 1 -and (Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $original -and (Count '/a-t0') -eq 0) 'unchanged'
    $dlg = Open-Dialog; Pick $dlg @(0, 2)
    Check '2: choosing tabs enables Open selected' ([RecDlg]::IsWindowEnabled([RecDlg]::GetDlgItem($dlg, 1))) 'enabled'
    Click $dlg 1
    Check '2: the dialog closes after Open selected' (Wait-Gone $title) 'closed'
    Check '2: only the chosen tabs open (1 fresh + 2), the first loads now, the other waits' ((Tabs) -eq 3 -and (Wait-Count '/a-t0' 0) -and (Count '/a-t2') -eq 0) "tabs=$(Tabs) t0=$(Count '/a-t0') t2=$(Count '/a-t2')"
    Check '2: the opened tabs are saved into the current session' (Session-Has "$base/a-t2") 'session has a-t2'
    Check '2: a partial choice leaves the archive in place, unchanged' ((Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $original) 'archive kept'
    $dlg = Open-Dialog; Click $dlg 503
    $lb = [RecDlg]::GetDlgItem($dlg, 502); Check '2: Select all selects every tab and enables Open selected' ([RecDlg]::IsWindowEnabled([RecDlg]::GetDlgItem($dlg, 1))) "enabled; dialog=$dlg rows=$([RecDlg]::SendMessageW($lb, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero)) selected=$([RecDlg]::SendMessageW($lb, 0x190, [IntPtr]::Zero, [IntPtr]::Zero)) dialogs=$([RecDlg]::Count($process.Id, $title))" # diagnostics: LB_GETCOUNT, LB_GETSELCOUNT, open recovery dialogs
    Click $dlg 1; [void](Wait-Gone $title)
    Check '2: a full choice opens them all (3 + 3)' ((Tabs) -eq 6) "tabs=$(Tabs)"
    $retired = $false; for ($i = 0; $i -lt 100 -and !$retired; $i++) { $retired = ((Archives).Count -eq 0 -and (Archives 'reopened').Count -eq 1); if (!$retired) { Start-Sleep -Milliseconds 200 } }
    Check '2: once the session is saved the archive is retired by rename, same bytes, never deleted' ($retired -and [IO.File]::ReadAllText((Archives 'reopened')[0].FullName) -ceq $original) "recovered=$((Archives).Count) reopened=$((Archives 'reopened').Count)"
    Send-NativeCommand $process $data 'recover-tabs'
    $m = Dismiss-Box; Check '2: with nothing left the user is told so (and the box closes)' (($m -like '*no previous tabs*') -and $script:boxGone) "message=$m gone=$script:boxGone"
    Check '2: closing completes' (Close-Window) "closed $script:closeDiag"
    # 3. Malformed archives.
    $data = New-Profile 'b' 0
    [IO.File]::WriteAllText((Join-Path $data 'native-session-recovered-100-7.v1'), (Session-Text 'b' 3))
    [IO.File]::WriteAllText((Join-Path $data 'native-session-recovered-200-7.v1'), 'this is not a session')
    $process = Launch; Start-Sleep -Seconds 2
    $dlg = Open-Dialog
    Check '3: a newer damaged archive is skipped and the older valid one is offered' ($dlg -ne [IntPtr]::Zero -and [RecDlg]::SendMessageW([RecDlg]::GetDlgItem($dlg, 502), 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 3) 'list count'
    Click $dlg 2; [void](Wait-Gone $title)
    Remove-Item -LiteralPath (Join-Path $data 'native-session-recovered-100-7.v1')
    Send-NativeCommand $process $data 'recover-tabs'
    Check '3: with only a damaged archive the message says it could not be read' ((Dismiss-Box) -like '*could not be read*') 'message'
    Check '3: the damaged file is kept, untouched, and nothing opened' ([IO.File]::ReadAllText((Join-Path $data 'native-session-recovered-200-7.v1')) -ceq 'this is not a session' -and (Tabs) -eq 1) 'kept'
    Check '3: closing completes' (Close-Window) 'closed'
    # 4. A failure while retiring the archive: the file is locked against rename.
    $data = New-Profile 'c' 0; $arc = Join-Path $data 'native-session-recovered-300-7.v1'; [IO.File]::WriteAllText($arc, (Session-Text 'c' 2))
    $process = Launch; Start-Sleep -Seconds 2
    $lock = [IO.File]::Open($arc, 'Open', 'Read', 'Read') # no FileShare.Delete: rename fails
    $dlg = Open-Dialog; Click $dlg 503; Click $dlg 1; [void](Wait-Gone $title)
    Check '4: the tabs still open when the archive cannot be retired' ((Tabs) -eq 3 -and (Wait-Count '/c-t0' 0)) "tabs=$(Tabs)"
    $msg = Dismiss-Box
    Check '4: the user is told the saved copy will still be offered' ($msg -like '*still be offered*') $msg
    $lock.Dispose(); $lock = $null
    Check '4: the archive is still there and offered again' ((Archives).Count -eq 1) "archives=$((Archives).Count)"
    $dlg = Open-Dialog; Check '4: the dialog offers it again after the failure' ($dlg -ne [IntPtr]::Zero) 'dialog'; Click $dlg 2; [void](Wait-Gone $title)
    Check '4: closing completes' (Close-Window) 'closed'
    # 5. Another failure during recovery.
    $data = New-Profile 'd' 0; [IO.File]::WriteAllText((Join-Path $data 'native-session-recovered-400-7.v1'), (Session-Text 'd' 3))
    $process = Launch; Start-Sleep -Seconds 2
    $dlg = Open-Dialog; Click $dlg 503; Click $dlg 1; [void](Wait-Gone $title)
    Check '5: the first recovered tab loads' (Wait-Count '/d-t0' 0) "t0=$(Count '/d-t0')"
    $b = $null; for ($i = 0; $i -lt 75 -and !$b; $i++) { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 300; $l = Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -match '^browserFailure=' }; if ($l -match 'browserPid=([0-9]+)' -and [int]$Matches[1] -ne 0) { $b = [int]$Matches[1] } }
    Check '5: the owned browser process is identifiable' ($b -gt 0) "pid=$b"
    Stop-Process -Id $b -Force; Start-Sleep -Seconds 4; $process.Refresh()
    Check '5: the shell survives a browser failure during recovery and reports it' (!$process.HasExited -and ((Failure-State) -match 'browserFailure=handled')) (Failure-State)
    Check '5: closing completes' (Close-Window) 'closed'
    $kept = (Archives).Count + (Archives 'reopened').Count
    Check '5: the archive is not lost (still offered or retired by rename after its tabs were saved)' ($kept -eq 1) "recovered=$((Archives).Count) reopened=$((Archives 'reopened').Count)"
    # The recovered tabs are now ordinary session tabs; a failed restore of them is quarantined again instead of looping.
    if ($FaultExe) {
        $process = Launch @('--test-fault=browser-before-controller') $FaultExe; Start-Sleep -Seconds 5
        Check '5: a restore of the recovered tabs that fails again does not crash or loop the shell' (!$process.HasExited -and ((Failure-State) -match 'browserFailure=handled')) (Failure-State)
        Check '5: closing completes' (Close-Window) 'closed'
    } else { [IO.File]::WriteAllText((Join-Path $data native-session-restoring), ''); $checks.Add(@{ name = 'SKIPPED 5 (seam half): no -FaultExe; an interrupted restore is seeded with the marker'; success = $true; value = 'seeded' }) }
    $process = Launch; Start-Sleep -Seconds 2
    Check '5: the next launch opens one fresh tab and archives the session again' ((Tabs) -eq 1 -and (Archives).Count -ge 1) "tabs=$(Tabs) archives=$((Archives).Count)"
    $dlg = Open-Dialog
    Check '5: the dialog offers the recovered tabs again' ($dlg -ne [IntPtr]::Zero -and [RecDlg]::SendMessageW([RecDlg]::GetDlgItem($dlg, 502), 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -ge 3) 'offered'
    Click $dlg 2; [void](Wait-Gone $title)
    Check '5: closing completes' (Close-Window) 'closed'
    # 6. A failure during a partial recovery, with a current session already open: nothing is overwritten and nothing is lost.
    $data = New-Profile 'e' 2; $arc = Join-Path $data 'native-session-recovered-500-7.v1'; [IO.File]::WriteAllText($arc, (Session-Text 'f' 3)); $arcBytes = [IO.File]::ReadAllText($arc)
    $process = Launch; Check '6: the current session restores (2 tabs)' ((Wait-Count '/e-t0' 0) -and (Tabs) -eq 2) "tabs=$(Tabs)"
    Start-Sleep -Seconds 6
    $dlg = Open-Dialog; Pick $dlg @(1); Click $dlg 1; [void](Wait-Gone $title)
    Check '6: the one chosen archived tab opens next to the current ones' ((Wait-Count '/f-t1' 0) -and (Tabs) -eq 3) "tabs=$(Tabs) f-t1=$(Count '/f-t1')"
    $b = $null; for ($i = 0; $i -lt 75 -and !$b; $i++) { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 300; $l = Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -match '^browserFailure=' }; if ($l -match 'browserPid=([0-9]+)' -and [int]$Matches[1] -ne 0) { $b = [int]$Matches[1] } }
    Stop-Process -Id $b -Force; Start-Sleep -Seconds 4; $process.Refresh()
    Check '6: the shell survives and the failure is handled' (!$process.HasExited -and ((Failure-State) -match 'browserFailure=handled')) (Failure-State)
    Check '6: closing completes' (Close-Window) 'closed'
    $sess = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
    Check '6: the current session kept its own tabs and gained the recovered one (not overwritten)' ($sess.Contains("$base/e-t0") -and $sess.Contains("$base/e-t1") -and $sess.Contains("$base/f-t1")) ($sess -replace "`n",'|')
    Check '6: the partly reopened archive is untouched and still offered' ((Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $arcBytes -and (Archives 'reopened').Count -eq 0) "archives=$((Archives).Count)"
    $process = Launch; Start-Sleep -Seconds 3
    Check '6: the next launch restores the saved session (3 tabs) without any extra archive or loop' ((Tabs) -eq 3 -and (Archives).Count -eq 1) "tabs=$(Tabs) archives=$((Archives).Count)"
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($lock) { $lock.Dispose() }
    if ($process) { Stop-NativeFixture $process $data }
    Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; checks = $checks.ToArray(); failure = $failure
        dialogsFoundBeforeVisible = $script:earlyFinds;
        scope = 'Owned instances, owned user-data-dirs, loopback GET fixtures. Dialogs are driven with window messages to their own controls (no keystrokes, no mouse). Case 1 uses the test-only --test-fault=browser-before-controller seam (needs --test-open-file), which reports the browser failure after the environment exists and before any controller is created. Narrator, visible focus rendering and physical keyboard traversal need owner interaction.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
