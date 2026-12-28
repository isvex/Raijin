[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The custom title strip must never be covered by a system (Vista/Aero-looking) caption: while an owned, foreground window is minimized and restored,
# maximized and restored, moved and resized, the screen-copied strip is sampled continuously and must stay dark (a system caption reads light).
# Owned disposable profile, no input sent; only the window's own strip is copied.
$ErrorActionPreference='Stop'
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;
public static class FrameW{[DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();[DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);[DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int c);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string t);public delegate bool EnumProc(IntPtr h,IntPtr l);[DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc f,IntPtr l);[DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);public static IntPtr Other(uint pid,IntPtr main){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint q;GetWindowThreadProcessId(h,out q);if(q==pid&&h!=main&&IsWindowVisible(h)){RECT r;GetWindowRect(h,out r);if(r.R-r.L>200&&r.B-r.T>100){found=h;return false;}}return true;},IntPtr.Zero);return found;}[DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool r);public struct RECT{public int L,T,R,B;}}
"@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-frame-caption-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
function Light($h){$r=New-Object FrameW+RECT;[void][FrameW]::GetWindowRect($h,[ref]$r);if($r.R-$r.L -lt 300 -or $r.L -lt -5000){return $null}
 $w=[Math]::Min(420,$r.R-$r.L-40);$bmp=[Drawing.Bitmap]::new($w,40);$g=[Drawing.Graphics]::FromImage($bmp)
 try{$g.CopyFromScreen($r.L+20,$r.T+2,0,0,$bmp.Size);$lum=0;$n=0;for($x=100;$x -lt $w-10;$x+=11){for($y=3;$y -lt 36;$y+=6){$c=$bmp.GetPixel($x,$y);$lum+=($c.R+$c.G+$c.B)/3;$n++}};if($lum/$n -ge 90 -and !$script:shot){$script:shot=$true;$script:when=$script:phase;$full=[Drawing.Bitmap]::new(900,120);$g2=[Drawing.Graphics]::FromImage($full);$g2.CopyFromScreen($r.L,$r.T,0,0,$full.Size);$full.Save((Join-Path (Split-Path $Output) 'bright-strip.png'));$g2.Dispose();$full.Dispose()};$lum/$n}finally{$g.Dispose();$bmp.Dispose()}}
$script:worst=0;$script:samples=0;$script:dialogs=0
function Watch($h,[int]$ms){$end=(Get-Date).AddMilliseconds($ms);while((Get-Date) -lt $end){$v=Light $h;if($null -ne $v){$script:samples++;if($v -gt $script:worst){$script:worst=$v}};Start-Sleep -Milliseconds 40}}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 80 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep 2
 $p.Refresh();$h=$p.MainWindowHandle;[void][FrameW]::SetForegroundWindow($h);Start-Sleep 1
 $fg=[FrameW]::GetForegroundWindow();$o=0;[void][FrameW]::GetWindowThreadProcessId($fg,[ref]$o)
 Check 'the owned window is in the foreground before sampling' ($o -eq $p.Id) "fg pid=$o"
 Watch $h 500
 for($round=0;$round -lt 2;$round++){
  $script:phase="minimize";[void][FrameW]::ShowWindow($h,6);Start-Sleep -Milliseconds 700;$script:phase="restore";[void][FrameW]::ShowWindow($h,9);Watch $h 900
  $script:phase="maximize";[void][FrameW]::ShowWindow($h,3);Watch $h 900;$script:phase="restore";[void][FrameW]::ShowWindow($h,9);Watch $h 900
  $script:phase="move";foreach($pos in @(@(60,60,1100,760),@(200,120,1000,700),@(40,40,1360,900))){[void][FrameW]::MoveWindow($h,$pos[0],$pos[1],$pos[2],$pos[3],$true);Watch $h 300}
 }
 # The space dialog (what clicking Spaces opens) is modal: opening and closing it disables, activates and re-enables the main window again and again.
 for($k=0;$k -lt 6;$k++){
  $script:phase="dialog-open";[void][FrameW]::PostMessage($h,0x8004,[IntPtr]2,[IntPtr]::Zero);Watch $h 500
  $dlg=[IntPtr]::Zero;for($j=0;$j -lt 10 -and $dlg -eq [IntPtr]::Zero;$j++){$dlg=[FrameW]::Other([uint32]$p.Id,$h);if($dlg -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}}
  $script:phase="dialog-close";if($dlg -ne [IntPtr]::Zero){$script:dialogs++;[void][FrameW]::PostMessage($dlg,0x0111,[IntPtr]2,[IntPtr]::Zero)};Watch $h 500
 }
 Check 'the space dialog opened and closed repeatedly' ($script:dialogs -ge 4) "dialogs=$($script:dialogs)"
 Check 'the title strip stayed dark through minimize, maximize, move, resize and the space dialog' ($script:samples -gt 40 -and $script:worst -lt 90) "samples=$($script:samples) brightest strip average=$([int]$script:worst) first bright during=$($script:when)"
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile; owned foreground window; screen copy of the window strip only.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize





