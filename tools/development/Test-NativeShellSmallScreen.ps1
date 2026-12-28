[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# Window placement on small and large usable areas, on OWNED instances only. The usable area is SIMULATED with the test-only
# --test-work-area=L,T,R,B argument (honoured only with --test-open-file), so the geometry of 1024x768, 1366x768, 1920x1080 and 2560x1440
# displays can be checked on any host. This is NOT a physical-display or physical-DPI test: the host's real scaling is only read
# and recorded. Per area: the window opens inside it, the minimum size never exceeds it, and an error box (the same MessageBox the
# recovery notice uses) stays inside the monitor's real work area (Windows centres a MessageBox on the monitor).
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;using System.Text;
public static class SmallScreen{
 delegate bool E(IntPtr h,IntPtr l);
 [StructLayout(LayoutKind.Sequential)] public struct RC{public int L,T,R,B;}
 [DllImport("user32.dll")]static extern bool EnumWindows(E f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,E f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RC r);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool r);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static IntPtr Box(int pid){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);if(p==pid&&c.ToString()=="#32770"){f=h;return false;}return true;},IntPtr.Zero);return f;}
 public static IntPtr Button(IntPtr box){IntPtr f=IntPtr.Zero;EnumChildWindows(box,(h,l)=>{var c=new StringBuilder(64);GetClassNameW(h,c,64);if(c.ToString()=="Button"){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
"@
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
function Rect($h) { $r = New-Object SmallScreen+RC; [void][SmallScreen]::GetWindowRect($h, [ref]$r); $r }
function Inside($r, $a) { $r.L -ge $a[0] -and $r.T -ge $a[1] -and $r.R -le $a[2] -and $r.B -le $a[3] }
$real = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
# name, area (physical pixels, inside the host's primary monitor so the window stays visible)
$areas = @(
    @('1024x768 minus taskbar', @(0, 0, 1024, 728)),
    @('1024x768 offset inside a larger monitor', @(200, 100, 1224, 828)),
    @('1366x768 minus taskbar', @(0, 0, 1366, 728)),
    @('1920x1080 minus taskbar', @(0, 0, 1920, 1040))
)
if ($real.Width -ge 2560 -and $real.Height -ge 1400) { $areas += , @('2560x1440 minus taskbar', @(0, 0, 2560, 1400)) }
try {
    foreach ($case in $areas) {
        $name = $case[0]; $a = $case[1]
        if ($a[2] -gt $real.Right -or $a[3] -gt $real.Bottom) { $checks.Add(@{ name = "SKIPPED $name"; success = $true; value = "host work area is only $($real.Width)x$($real.Height)" }); continue }
        $data = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-small-screen-' + [guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($data)
        $process = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file', "--test-work-area=$($a -join ',')") -PassThru
        $h = Wait-Window $process 20; if ($h -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }
        Start-Sleep -Seconds 2
        $dpi = [SmallScreen]::GetDpiForWindow($h); $scale = $dpi / 96.0
        $r = Rect $h
        Check "$name`: the window opens entirely inside the usable area" (Inside $r $a) "rect=$($r.L),$($r.T),$($r.R),$($r.B) area=$($a -join ',') host dpi=$dpi"
        [void][SmallScreen]::MoveWindow($h, $a[0], $a[1], 300, 300, $true); Start-Sleep -Milliseconds 500
        $r = Rect $h
        $minW = [Math]::Min([Math]::Round(800 * $scale), $a[2] - $a[0]); $minH = [Math]::Min([Math]::Round(560 * $scale), $a[3] - $a[1])
        Check "$name`: the minimum size is the design minimum, never larger than the usable area" ((($r.R - $r.L) -eq $minW) -and (($r.B - $r.T) -eq $minH)) "got $($r.R - $r.L)x$($r.B - $r.T) expected ${minW}x${minH}"
        [void][SmallScreen]::MoveWindow($h, $a[0], $a[1], [Math]::Min(1360, $a[2] - $a[0]), [Math]::Min(900, $a[3] - $a[1]), $true); Start-Sleep -Milliseconds 300 # back to a window that fits the area (the box centres on its owner)
        Send-NativeCommand $process $data 'fixture-error:Small-screen notice check: the buttons must stay reachable.'
        $box = [IntPtr]::Zero; for ($i = 0; $i -lt 50 -and $box -eq [IntPtr]::Zero; $i++) { $box = [SmallScreen]::Box($process.Id); if ($box -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 100 } }
        Check "$name`: the notice box appears" ($box -ne [IntPtr]::Zero) 'box'
        $br = Rect $box; $ok = Rect ([SmallScreen]::Button($box))
        # Windows centres a MessageBox on the monitor's real work area (not on its owner), so the simulated area cannot move it; the check is against the real one.
        $ra = @($real.Left, $real.Top, $real.Right, $real.Bottom)
        Check "$name`: the notice and its OK button are inside the monitor's real usable area" ((Inside $br $ra) -and (Inside $ok $ra)) "box=$($br.L),$($br.T),$($br.R),$($br.B) ok=$($ok.L),$($ok.T),$($ok.R),$($ok.B)"
        [void][SmallScreen]::SendMessageW([SmallScreen]::Button($box), 0xF5, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -Milliseconds 500
        Stop-NativeFixture $process $data; $process = $null
    }
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($process) { Stop-NativeFixture $process $data }
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; hostWorkArea = "$($real.Width)x$($real.Height)"; checks = $checks.ToArray(); failure = $failure
        scope = 'SIMULATED usable areas via --test-work-area (owned, test-only). Not a physical small display and not a physical-DPI test; the host scaling is read, not changed. Physical 1024x768 at 100% is covered by the Windows Sandbox installer run.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
