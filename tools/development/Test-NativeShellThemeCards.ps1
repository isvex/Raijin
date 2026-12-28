[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$ThemesFrom)
# Settings > Appearance with added store themes (owner request 2026-11-17), on an OWNED disposable profile seeded with a copy of themes a
# live run added (`ThemesFrom`: a profile's Themes folder). Controls are driven with WM_COMMAND to the Settings page's own dialog (no global
# input). Checks: one card per added theme, visible and named; choosing an added card uses it; choosing a built-in card returns to it and
# leaves the added themes listed; Remove (with its confirmation) deletes the theme in use and returns to the built-in theme.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'};$Output=[IO.Path]::Combine((Get-Location).Path,$Output) # .NET resolves relative paths from its own directory
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;using System.Collections.Generic;
public static class TcWin{
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,EnumProc f,IntPtr l);
 [DllImport("user32.dll")]public static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 public static string Text(IntPtr h){var s=new StringBuilder(256);GetWindowText(h,s,256);return s.ToString();}
 public static IntPtr Find(IntPtr main,int id){IntPtr f=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{if(GetDlgCtrlID(h)==id){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
'@
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/themecards-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
Copy-Item $ThemesFrom (Join-Path $data Themes) -Recurse;Remove-Item (Join-Path $data 'Themes\active.txt') -EA SilentlyContinue
$added=@(Get-ChildItem (Join-Path $data Themes) -Directory|%{(Get-Content (Join-Path $_.FullName theme.json) -Raw -Encoding UTF8|ConvertFrom-Json)})
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20}}
function Active{$f=Join-Path $data 'Themes\active.txt';if(Test-Path $f){(Get-Content $f -Raw).Trim()}else{''}}
function Choose([int]$id){$h=[TcWin]::Find($p.MainWindowHandle,$id);[void][TcWin]::SendMessageW([TcWin]::GetParent($h),0x0111,[IntPtr]$id,$h);Start-Sleep -Milliseconds 800}
function Shot([string]$n){$h=$p.MainWindowHandle;$r=New-Object TcWin+RECT;[void][TcWin]::GetWindowRect($h,[ref]$r);$bmp=New-Object Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T);$g=[Drawing.Graphics]::FromImage($bmp);$dc=$g.GetHdc();[void][TcWin]::PrintWindow($h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=[IO.Path]::Combine((Split-Path ([IO.Path]::GetFullPath($Output))),"$n.png");$bmp.Save($f);$bmp.Dispose()}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$p=$null
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 Cmd 'settings';Start-Sleep 3
 $cards=@(760..767|%{[TcWin]::Find($p.MainWindowHandle,$_)}|?{$_ -ne [IntPtr]::Zero -and [TcWin]::IsWindowVisible($_)})
 $names=@($cards|%{[TcWin]::Text($_)})
 Check 'one visible card per added theme, named with its source' ($cards.Count -eq $added.Count -and @($added|?{$n=$_.name;!($names|?{$_ -like "$n theme: added from*"})}).Count -eq 0) ($names -join ' | ')
 Check 'no Remove button while a built-in theme is in use' (![TcWin]::IsWindowVisible([TcWin]::Find($p.MainWindowHandle,768))) ''
 Choose 760;$a1=Active
 Check 'choosing an added card uses that theme' ($a1 -ne '' -and $added.id -contains $a1) $a1
 Shot 'theme-cards'
 Choose 112;$a2=Active;$still=@(760..767|%{[TcWin]::Find($p.MainWindowHandle,$_)}|?{$_ -ne [IntPtr]::Zero -and [TcWin]::IsWindowVisible($_)}).Count
 Check 'choosing a built-in card returns to it and keeps the added themes listed' ($a2 -eq '' -and $still -eq $added.Count) "active='$a2', $still cards"
 Choose 761;$a3=Active;$rm=[TcWin]::Find($p.MainWindowHandle,768)
 Check 'the Remove button shows while an added theme is in use' ($a3 -ne '' -and [TcWin]::IsWindowVisible($rm)) $a3
 [void][TcWin]::PostMessageW([TcWin]::GetParent($rm),0x0111,[IntPtr]768,$rm)
 $box=[IntPtr]::Zero;for($i=0;$i -lt 40 -and $box -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 150;$h=[TcWin]::FindWindowW('#32770','Remove theme');if($h -ne [IntPtr]::Zero){$o=0;[void][TcWin]::GetWindowThreadProcessId($h,[ref]$o);if($o -eq $p.Id){$box=$h}}}
 if($box -ne [IntPtr]::Zero){[void][TcWin]::SendMessageW($box,0x0111,[IntPtr]6,[IntPtr]::Zero)};Start-Sleep 1 # IDYES
 $left=@(Get-ChildItem (Join-Path $data Themes) -Directory).Count;$a4=Active
 Check 'Remove (confirmed) deletes the theme in use and returns to the built-in theme' ($box -ne [IntPtr]::Zero -and $a4 -eq '' -and $left -eq $added.Count-1 -and !(Get-ChildItem (Join-Path $data Themes) -Directory|?{(Get-Content (Join-Path $_.FullName theme.json) -Raw) -like "*$a3*"})) "confirm=$($box -ne [IntPtr]::Zero), $left themes left"
 $cards=@(760..767|%{[TcWin]::Find($p.MainWindowHandle,$_)}|?{$_ -ne [IntPtr]::Zero -and [TcWin]::IsWindowVisible($_)}).Count
 Check 'the Settings page shows one card fewer' ($cards -eq $added.Count-1) "$cards cards"
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}}
 $failure=if($checks.Count -lt 7){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
