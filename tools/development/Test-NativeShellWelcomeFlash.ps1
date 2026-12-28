[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Presses=16)
# First-run welcome without white flashes (owner report 2026-11-17: the welcome flashed white on Next and on every press). OWNED disposable
# profile, test-only --test-welcome; buttons are pressed with BM_CLICK posted to the owned window (no global input). The default theme is dark.
# Checks: (1) the welcome answers WM_CTLCOLORBTN with the empty brush, so Windows never pre-fills its owner-drawn buttons with the system
# button colour (the cause of the flash); (2) while Next/Back are pressed repeatedly, screen samples of the button area never turn mostly white.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class WfWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern IntPtr GetDC(IntPtr h);
 [DllImport("user32.dll")]public static extern int ReleaseDC(IntPtr h,IntPtr dc);
 [DllImport("gdi32.dll")]public static extern IntPtr GetStockObject(int i);
 [DllImport("user32.dll")]public static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]public static extern IntPtr GetAncestor(IntPtr h,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool BringWindowToTop(IntPtr h);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool f);
 public static void Front(IntPtr h){uint p;uint fg=GetWindowThreadProcessId(GetForegroundWindow(),out p);uint me=GetCurrentThreadId();bool a=fg!=me&&AttachThreadInput(me,fg,true);BringWindowToTop(h);SetForegroundWindow(h);if(a)AttachThreadInput(me,fg,false);}
 public static bool OnTop(IntPtr win,RECT r){var p=new POINT{X=(r.L+r.R)/2,Y=(r.T+r.B)/2};return GetAncestor(WindowFromPoint(p),2)==win;}
}
'@
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/welcomeflash-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
function WhiteShare($r){$w=$r.R-$r.L;$h=$r.B-$r.T;$bmp=New-Object Drawing.Bitmap $w,$h;$g=[Drawing.Graphics]::FromImage($bmp);$g.CopyFromScreen($r.L,$r.T,0,0,$bmp.Size);$g.Dispose();$white=0;$n=0;for($y=2;$y -lt $h-2;$y+=3){for($x=2;$x -lt $w-2;$x+=3){$c=$bmp.GetPixel($x,$y);$n++;if($c.R -gt 225 -and $c.G -gt 225 -and $c.B -gt 225){$white++}}};$bmp.Dispose();if($n){$white/$n}else{0}}
$p=$null
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-welcome') -PassThru
 $win=[IntPtr]::Zero;for($i=0;$i -lt 100 -and $win -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 100;$h=[WfWin]::FindWindowW('RaijinWelcome','Welcome to Raijin');if($h -ne [IntPtr]::Zero){$o=0;[void][WfWin]::GetWindowThreadProcessId($h,[ref]$o);if($o -eq $p.Id){$win=$h}}}
 if($win -eq [IntPtr]::Zero){throw 'No owned welcome window.'};Start-Sleep 1
 # (1) The brush the welcome gives its buttons' background.
 $next=[WfWin]::GetDlgItem($win,11);$dc=[WfWin]::GetDC($next);$brush=[WfWin]::SendMessageW($win,0x0135,$dc,$next);[void][WfWin]::ReleaseDC($next,$dc)
 Check "the welcome's buttons are never pre-filled with the system button colour (WM_CTLCOLORBTN answers the empty brush)" ($brush -eq [WfWin]::GetStockObject(5)) "brush $brush, empty brush $([WfWin]::GetStockObject(5))"
 # (2) Screen samples of the footer (Back and Next) while pressing Next and Back repeatedly; the default theme is dark, so white = a flash.
 [WfWin]::Front($win);Start-Sleep -Milliseconds 500;$r=New-Object WfWin+RECT;[void][WfWin]::GetWindowRect($win,[ref]$r)
 $foot=New-Object WfWin+RECT;$foot.L=$r.R-[int](($r.R-$r.L)*0.30);$foot.R=$r.R-8;$foot.B=$r.B-12;$foot.T=$r.B-[int](($r.B-$r.T)*0.12)
 if(![WfWin]::OnTop($win,$foot)){Check 'press samples were taken with the welcome on top' $false 'another window covers the welcome; samples skipped'}else{
  $base=WhiteShare $foot;$max=0;$samples=0
  for($k=0;$k -lt $Presses;$k++){$id=if($k%2 -eq 0){11}else{10};$b=[WfWin]::GetDlgItem($win,$id);if($b -eq [IntPtr]::Zero -or ![WfWin]::IsWindowVisible($b)){$b=[WfWin]::GetDlgItem($win,11)}
   [void][WfWin]::PostMessageW($b,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);for($s=0;$s -lt 25;$s++){$v=WhiteShare $foot;$samples++;if($v -gt $max){$max=$v}};Start-Sleep -Milliseconds 150}
  Check 'pressing Next and Back never flashes the footer white' ($max -le [Math]::Max(0.25,$base+0.15)) ("max white share {0:P0} over {1} samples (resting {2:P0})" -f $max,$samples,$base)}
}finally{if($p -and !$p.HasExited){foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}}
 $failure=if($checks.Count -lt 2){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
