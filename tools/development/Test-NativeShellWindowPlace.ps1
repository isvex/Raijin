[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# The main window's first-start size and its remembered size, place and maximized state (window_place.rs; owner report 2026-12-10:
# "in 4K TV ... it opens it in a small window"). OWNED instances only, each with its own data folder. A large display is SIMULATED with
# the test-only --test-work-area (honoured only with --test-open-file); the host's real scaling is only read. Never sends keystrokes:
# the window is maximized, moved and closed with window messages to the verified owned window.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;
public static class WinPlace{
 [StructLayout(LayoutKind.Sequential)] public struct RC{public int L,T,R,B;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RC r);
 [DllImport("user32.dll")]public static extern bool IsZoomed(IntPtr h);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int c);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool r);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
}
"@
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = "$value" }); if (!$ok) { throw "Failed: $name ($value)" } }
function Rect($h) { $r = New-Object WinPlace+RC; [void][WinPlace]::GetWindowRect($h, [ref]$r); $r }
$root = Join-Path $env:LOCALAPPDATA ("RaijinDevTests\winplace-" + [guid]::NewGuid().ToString('N'))
function Start-One($data, [string[]]$extra) {
    New-Item -ItemType Directory -Force -Path $data | Out-Null
    $p = Start-Process -FilePath $NativeExe -ArgumentList (@('--data-dir', ('"' + $data + '"'), '--test-open-file') + $extra) -PassThru
    for ($i = 0; $i -lt 100 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 150; $p.Refresh() }
    if ($p.MainWindowHandle -eq 0) { throw 'No owned window' }
    Start-Sleep -Milliseconds 800; $p.Refresh(); $p
}
function Stop-One($p) { [void][WinPlace]::PostMessageW($p.MainWindowHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero); if (!$p.WaitForExit(15000)) { $p.Kill() } }
try {
    $real = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    # 1. First start on a large usable area at the host's scaling (3840 wide at 100 % opens maximized; on a scaled host the scaled size decides).
    $data = Join-Path $root 'large'
    $process = Start-One $data @('--test-work-area=0,0,3840,2110'); $h = $process.MainWindowHandle; $dpi = [WinPlace]::GetDpiForWindow($h)
    $want = (1360 * $dpi / 96) -lt (3840 * 0.45)
    Check 'a first start on a display where the usual size would be small opens maximized (windowed when it is not small)' ([WinPlace]::IsZoomed($h) -eq $want) "dpi=$dpi zoomed=$([WinPlace]::IsZoomed($h)) want=$want"
    if (!$want) { [void][WinPlace]::ShowWindow($h, 3); Start-Sleep -Milliseconds 500 }
    Stop-One $process; $process = $null
    Check 'closing a maximized window remembers it' ((Get-Content (Join-Path $data 'native-window.txt') -Raw).Trim().EndsWith(',1')) (Get-Content (Join-Path $data 'native-window.txt') -Raw)
    $process = Start-One $data @(); $h = $process.MainWindowHandle
    Check 'the next start opens maximized again' ([WinPlace]::IsZoomed($h)) "zoomed=$([WinPlace]::IsZoomed($h))"
    # 2. Restore, move and resize inside the real work area, close, reopen: same rectangle, not maximized.
    [void][WinPlace]::ShowWindow($h, 9); Start-Sleep -Milliseconds 400
    $x = $real.Left + 200; $y = $real.Top + 150; $w = [Math]::Min(1100, $real.Width - 300); $ht = [Math]::Min(700, $real.Height - 250)
    [void][WinPlace]::MoveWindow($h, $x, $y, $w, $ht, $true); Start-Sleep -Milliseconds 500; $before = Rect $h
    Stop-One $process; $process = $null
    $process = Start-One $data @(); $h = $process.MainWindowHandle; $after = Rect $h
    Check 'a moved and resized window reopens at the same size and place, not maximized' (!([WinPlace]::IsZoomed($h)) -and $after.L -eq $before.L -and $after.T -eq $before.T -and $after.R -eq $before.R -and $after.B -eq $before.B) "before=$($before.L),$($before.T),$($before.R),$($before.B) after=$($after.L),$($after.T),$($after.R),$($after.B)"
    Stop-One $process; $process = $null
    # 3. A damaged file is ignored: the window still opens normally inside the screen.
    Set-Content -LiteralPath (Join-Path $data 'native-window.txt') -Value 'garbage,1,2' -Encoding ascii
    $process = Start-One $data @(); $h = $process.MainWindowHandle; $r = Rect $h
    Check 'a damaged saved size is ignored and the window opens inside the screen' ($r.L -ge $real.Left - 16 -and $r.T -ge $real.Top - 16 -and $r.R -le $real.Right + 16 -and $r.B -le $real.Bottom + 16 -and ($r.R - $r.L) -ge 400) "rect=$($r.L),$($r.T),$($r.R),$($r.B)"
    Stop-One $process; $process = $null
    # 4. A size saved for a monitor that is gone is brought back onto this one.
    Set-Content -LiteralPath (Join-Path $data 'native-window.txt') -Value "$($real.Right + 5000),100,$($real.Right + 6200),900,0" -Encoding ascii
    $process = Start-One $data @(); $h = $process.MainWindowHandle; $r = Rect $h
    Check 'a size saved on a monitor that is gone reopens on this screen' ($r.L -lt $real.Right -and $r.R -gt $real.Left) "rect=$($r.L),$($r.T),$($r.R),$($r.B)"
    Stop-One $process; $process = $null
} catch { $failure = $_.Exception.Message } finally {
    if ($process -and !$process.HasExited) { $process.Kill() }
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    if (!$failure -and $checks.Count -lt 6) { $failure = 'did not complete' }
    @{ checks = $checks; failure = $failure } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Output -Encoding utf8
}
