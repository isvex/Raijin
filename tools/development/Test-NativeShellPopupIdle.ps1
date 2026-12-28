[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Rounds=2)
# Raijin stays idle around its popups (2026-11-28): opening or closing a prompt over a resting pointer used to start an endless
# WM_NCHITTEST/WM_MOUSELEAVE storm in the main window (a whole core, every timer starved; reproduced back to 0.10.127). On an OWNED
# disposable profile: opens and closes the site-permission flyout (test preview) and the add-extension flyout (owned fixture
# extension), checking host CPU stays low and the window still takes commands. Messages go to the owned windows only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class PiWin{
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(EnumProc f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static IntPtr Find(int pid,string title){IntPtr r=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassName(h,c,64);var t=new StringBuilder(256);GetWindowText(h,t,256);if(p==pid&&c.ToString()=="#32770"&&t.ToString()==title&&IsWindowVisible(h)){r=h;return false;}return true;},IntPtr.Zero);return r;}
}
'@
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/popup-idle-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $work data;$ext=Join-Path $work ext;[void][IO.Directory]::CreateDirectory($data);[void][IO.Directory]::CreateDirectory($ext)
[IO.File]::WriteAllText((Join-Path $ext 'manifest.json'),'{"manifest_version":3,"name":"Raijin Idle Check","version":"1.0","permissions":["storage","tabs"],"host_permissions":["<all_urls>"]}')
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20};Start-Sleep -Milliseconds 300;!(Test-Path $f)}
function Dialog($title){$d=[IntPtr]::Zero;for($k=0;$k -lt 40 -and $d -eq [IntPtr]::Zero;$k++){Start-Sleep -Milliseconds 100;$d=[PiWin]::Find($p.Id,$title)};$d}
function Cpu{$c1=(Get-Process -Id $p.Id).TotalProcessorTime.TotalMilliseconds;Start-Sleep 2;[int]((Get-Process -Id $p.Id).TotalProcessorTime.TotalMilliseconds-$c1)}
$p=$null
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($k=0;$k -lt 100;$k++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 5
 foreach($round in 1..$Rounds){
  [void](Cmd 'dialog-preview-permission');$d=Dialog "Raijin $([char]0x2014) Site permission";$open=Cpu
  if($d -ne [IntPtr]::Zero){[void][PiWin]::PostMessageW($d,0x111,[IntPtr]2,[IntPtr]::Zero)};Start-Sleep -Milliseconds 500;$closed=Cpu
  Check "[$round] the permission flyout opens and closes with Raijin idle" ($d -ne [IntPtr]::Zero -and $open -lt 600 -and $closed -lt 600) "cpu ms per 2 s: open=$open closed=$closed"
  $took=Cmd "ext-add-review:$ext";$d=Dialog 'Add extension';$open=Cpu
  if($d -ne [IntPtr]::Zero){[void][PiWin]::PostMessageW($d,0x111,[IntPtr]2,[IntPtr]::Zero)};Start-Sleep -Milliseconds 500;$closed=Cpu
  Check "[$round] the add-extension flyout opens and closes with Raijin idle" ($took -and $d -ne [IntPtr]::Zero -and $open -lt 600 -and $closed -lt 600) "cpu ms per 2 s: open=$open closed=$closed"
  Check "[$round] Raijin still takes commands afterwards" (Cmd 'state') 'state'
 }
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}}
 $failure=if($checks.Count -lt 3*$Rounds){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
