[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Bookmarks (favorites) bar space and naming on an OWNED disposable profile with a loopback page (owner request 2026-11-17).
# Checks: with no favorites the page starts right under the address bar (no empty strip); adding the first favorite (the star, test command
# `bookmark`) brings the bar back at its full height; the new favorite gets a short name ("(2) Song title - Site" -> "Song title");
# removing it takes the strip away again.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use a fresh output file.'}
Add-Type @'
using System;using System.Runtime.InteropServices;using System.Text;
public static class BbWin{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X,Y;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]public static extern bool ScreenToClient(IntPtr h,ref POINT p);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,EnumProc f,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 public static IntPtr Render(IntPtr main){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{var s=new StringBuilder(64);GetClassName(h,s,64);if(s.ToString()=="Chrome_RenderWidgetHostHWND"&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static int Top(IntPtr main){var h=Render(main);if(h==IntPtr.Zero)return -1;RECT r;GetWindowRect(h,out r);var p=new POINT{X=r.L,Y=r.T};ScreenToClient(main,ref p);return p.Y;}
}
'@
function FreePort{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$p=$l.LocalEndpoint.Port;$l.Stop();$p}
$port=FreePort;$base="http://127.0.0.1:$port";$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/bbspace-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$serve={param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 5;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);[void]$r.ReadLine();while($r.ReadLine()){}
 $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>(2) Song title - Example Site</title><p>song</p>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nCache-Control: no-store`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Close()}}}finally{$l.Stop()}}
function Cmd([string]$t){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$t);$w=[Diagnostics.Stopwatch]::StartNew();while((Test-Path $f) -and $w.ElapsedMilliseconds -lt 5000){Start-Sleep -Milliseconds 20};Start-Sleep -Milliseconds 400}
function Books{$f=Get-ChildItem $data -Filter 'native-bookmarks.v1' -File -EA SilentlyContinue|Select -First 1;if($f){[IO.File]::ReadAllText($f.FullName)}else{''}}
$checks=[Collections.Generic.List[object]]::new();function Check($name,[bool]$ok,$value){$checks.Add([ordered]@{name=$name;success=$ok;value="$value"});Write-Host ("{0} {1} [{2}]" -f $(if($ok){'PASS'}else{'FAIL'}),$name,$value)}
$server=$null;$p=$null
try{
 $server=Start-Job -ScriptBlock $serve -ArgumentList $port;Start-Sleep 1
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 for($i=0;$i -lt 100;$i++){Start-Sleep -Milliseconds 100;$p.Refresh();if($p.MainWindowHandle -ne 0){break}};Start-Sleep 3
 Cmd "navigate-active:$base/song";Start-Sleep 5;$h=$p.MainWindowHandle;$bar=[math]::Round(34*[BbWin]::GetDpiForWindow($h)/96)
 $t0=[BbWin]::Top($h);Cmd 'bookmark';Start-Sleep 1;$t1=[BbWin]::Top($h);$saved=Books
 Check 'adding the first favorite brings the bar back at its full height' ($t0 -gt 0 -and [math]::Abs(($t1-$t0)-$bar) -le 1) "page top $t0 -> $t1 px, bar $bar px"
 Check 'without favorites the page starts right under the address bar (no empty strip)' ($t0 -gt 0 -and $t1-$t0 -ge $bar-1) "page top $t0 px without favorites"
 Check 'the new favorite gets a short name' ($saved -match "`tSong title`t" -or $saved -match "`tSong title(`r|`n|$)") (($saved -split "`n"|?{$_ -like "*$base*"}) -join ' ')
 Cmd 'bookmark';Start-Sleep 1;$t2=[BbWin]::Top($h)
 Check 'removing the last favorite takes the strip away again' ($t2 -eq $t0) "page top $t2 px (was $t0)"
}finally{if($p -and !$p.HasExited){try{Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)}catch{};foreach($i in (Tree $p.Id)|Sort -Descending){Stop-Process -Id $i -Force -EA SilentlyContinue}};if($server){Stop-Job $server;Remove-Job $server}
 $failure=if($checks.Count -lt 4){'did not complete'}elseif(@($checks|?{!$_.success}).Count){'check failed'}else{$null}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure}|ConvertTo-Json -Depth 4|Set-Content $Output}
