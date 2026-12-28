[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Web engine update notices (owner-approved previews 1, 2a, 2b and 3, 2026-12-08), owned disposable profiles only, no keystrokes.
# The real engine registers NewBrowserVersionAvailable and reports its version; the fixture channel then stands in for the two states
# the runtime cannot be made to produce on demand (a newer engine installed; an engine months out of date). Checks: the event is watched
# and the real engine's state follows the offline age rule; out of date shows the bar under the toolbar and the amber About card with
# "How to fix"; the bar dismisses and its "How to fix" opens Settings > About; a waiting engine update puts "Restart to finish update"
# first in the main menu (MSAA) and "Restart now" (primary) on the About card; private windows offer no restart; Restart closes the
# window and Raijin starts again by itself on the same profile.
$compatOptions=if($PSVersionTable.PSVersion.Major -ge 6){@{CompilerOptions='/nowarn:1701'}}else{@{}}
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -AssemblyName Accessibility
if(-not('EngineProbe' -as [type])){Add-Type -ReferencedAssemblies Accessibility @compatOptions @'
using System;using System.Text;using System.Runtime.InteropServices;using Accessibility;
public static class EngineProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]static extern int GetWindowLongW(IntPtr h,int i);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid g,[MarshalAs(UnmanagedType.IUnknown)]out object o);
 static string Cls(IntPtr h){var b=new StringBuilder(256);GetClassNameW(h,b,256);return b.ToString();}
 public static IntPtr Owned(int pid,string cls){IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&Cls(h)==cls&&IsWindowVisible(h)){result=h;return false;}return true;},IntPtr.Zero);return result;}
 // A control of the process's windows by dialog id and class: its text and style.
 public static string Control(int pid,int id,string cls,out int style){IntPtr found=IntPtr.Zero;
  EnumWindows((top,l)=>{uint p;GetWindowThreadProcessId(top,out p);if(p!=pid)return true;EnumChildWindows(top,(h,l2)=>{if(GetDlgCtrlID(h)==id&&Cls(h)==cls&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found==IntPtr.Zero;},IntPtr.Zero);
  style=found==IntPtr.Zero?0:GetWindowLongW(found,-16);if(found==IntPtr.Zero)return null;var b=new StringBuilder(1024);GetWindowTextW(found,b,1024);return b.ToString();}
 public static string Names(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;int hr=AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o);if(hr<0)throw new Exception("MSAA "+hr);var a=(IAccessible)o;var b=new StringBuilder();for(int i=1;i<=a.accChildCount;i++)b.Append((a.get_accName(i)??"").Replace("\n"," / ")+"\n");return b.ToString();}
}
'@}
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$owned=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function New-Profile{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-engine-'+[guid]::NewGuid().ToString('N')+'/data');[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Shell($data,[string[]]$extra){$p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home')+@($extra|Where-Object{$_})) -PassThru;$owned.Add(@{p=$p;data=$data});if((Wait-Window $p 30) -eq [IntPtr]::Zero){throw 'No window'};for($i=0;$i -lt 40;$i++){try{Send-NativeCommand $p $data 'state';break}catch{Start-Sleep -Milliseconds 250}};$p}
function Engine($p,$data,$cmd='state'){Send-NativeCommand $p $data "engine-update:$cmd";Start-Sleep -Milliseconds 400;$m=@{};foreach($kv in ((Get-Content (Join-Path $data native-engine-update-state.txt) -Raw).Trim() -split ';')){$k,$v=$kv -split '=',2;$m[$k]=$v};$m}
function Ctl($p,$id,$cls='Static'){$s=0;$t=[EngineProbe]::Control($p.Id,$id,$cls,[ref]$s);@{text=$t;style=$s}}
function Wait-Engine($p,$data){for($i=0;$i -lt 60;$i++){$e=Engine $p $data;if($e.watching -eq 'True' -and $e.version){return $e};Start-Sleep -Milliseconds 250};$e}
function Menu-Names($p,$data,$main){Send-NativeCommand $p $data 'menu-open';$menu=[IntPtr]::Zero;for($i=0;$i -lt 30 -and $menu -eq 0;$i++){$menu=[EngineProbe]::Owned($p.Id,'#32768');Start-Sleep -Milliseconds 100}
 if($menu -eq 0){return ''};$n=[EngineProbe]::Names($menu);[void][EngineProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300;$n}
try{
 $data=New-Profile;$p=Start-Shell $data;$main=[EngineProbe]::Owned($p.Id,'RaijinNativeShell')
 $e=Wait-Engine $p $data
 Check 'the engine''s NewBrowserVersionAvailable event is watched' ($e.watching -eq 'True') ($e|ConvertTo-Json -Compress)
 $major=[int](($e.version -split '\.')[0]);$expectStale=($major+4) -le [int]$e.expected
 Check 'the real engine''s state follows the offline age rule' ($e.version -match '^\d+\.\d+\.\d+\.\d+$' -and $e.state -eq $(if($expectStale){'Stale'}else{'Current'}) -and ($e.bar -eq 'True') -eq $expectStale) "version=$($e.version) expected=$($e.expected) state=$($e.state) bar=$($e.bar)"
 Send-NativeCommand $p $data 'settings';Start-Sleep 1;Send-NativeCommand $p $data 'settings-page:6';Start-Sleep 1
 if(!$expectStale){$b=Ctl $p 345 'Button';$l=Ctl $p 343
  Check 'About shows the engine version with Details when it is current' ($b.text -eq "Details$([char]0x2026)" -and $l.text -eq "Browsing engine  $($e.version)") "label=$($l.text) button=$($b.text)"}
 # Out of date (preview 3 and 2b)
 $old='139.0.3405.86';$e=Engine $p $data "version:$old"
 Check 'an engine months behind is out of date; the bar stays off Raijin''s own pages' ($e.state -eq 'Stale' -and $e.bar -eq 'False') ($e|ConvertTo-Json -Compress)
 $b=Ctl $p 345 'Button';$l=Ctl $p 343;$d=Ctl $p 344
 Check 'About marks the engine out of date with How to fix' ($l.text -eq "Browsing engine  $old  (out of date)" -and $b.text -eq 'How to fix' -and ($b.style -band 0xF) -eq 0 -and $d.text -like '*Microsoft Edge Update*') "label=$($l.text) button=$($b.text) style=$('{0:X}' -f $b.style) desc=$($d.text)"
 Send-NativeCommand $p $data 'close-settings' 2>$null;Start-Sleep -Milliseconds 500
 $e=Engine $p $data;Check 'the bar shows under the toolbar on a web page' ($e.state -eq 'Stale' -and $e.bar -eq 'True') ($e|ConvertTo-Json -Compress)
 $e=Engine $p $data 'dismiss'
 Check 'the bar dismisses' ($e.state -eq 'Stale' -and $e.bar -eq 'False') ($e|ConvertTo-Json -Compress)
 $e=Engine $p $data "version:$old";Check 'the bar shows again for a new check' ($e.bar -eq 'True') ($e|ConvertTo-Json -Compress)
 $e=Engine $p $data 'fix-bar';Start-Sleep 1;$b=Ctl $p 345 'Button'
 Check 'How to fix on the bar opens Settings > About and hides the bar' ($e.bar -eq 'False' -and $b.text -eq 'How to fix') "bar=$($e.bar) button=$($b.text)"
 # A newer engine is installed (preview 1 and 2a)
 $e=Engine $p $data 'ready'
 Check 'a waiting engine update replaces the warning (no bar)' ($e.state -eq 'Ready' -and $e.bar -eq 'False') ($e|ConvertTo-Json -Compress)
 $b=Ctl $p 345 'Button';$l=Ctl $p 343;$d=Ctl $p 344
 Check 'About offers Restart now as the primary button' ($b.text -eq 'Restart now' -and ($b.style -band 0xF) -eq 1 -and $l.text -eq "Browsing engine  $old" -and $d.text -like 'A security update for the web engine has installed*') "label=$($l.text) button=$($b.text) style=$('{0:X}' -f $b.style)"
 $names=Menu-Names $p $data $main;$rows=@($names -split "`n"|Where-Object{$_ -ne $null})
 Check 'the main menu starts with Restart to finish update, then a divider, then New tab' ($rows[0] -eq 'Restart to finish update / Web engine security fix' -and $rows[1].Trim() -eq '' -and $rows[2] -eq 'New tab') ($names -replace "`n",' | ')
 # Private windows keep no tabs across a restart: no restart offer there.
 $pdata=New-Profile;$pp=Start-Shell $pdata @('--inprivate');[void](Wait-Engine $pp $pdata);$pe=Engine $pp $pdata 'ready'
 $pn=Menu-Names $pp $pdata ([EngineProbe]::Owned($pp.Id,'RaijinNativeShell'))
 Check 'a private window offers no engine restart' ($pe.state -ne 'Ready' -and $pn -notlike '*Restart to finish update*') "state=$($pe.state) menu=$(($pn -split "`n")[0])"
 Stop-NativeFixture $pp $pdata
 # Restart: the window closes and Raijin starts again by itself on the same profile; a window of another profile keeps running.
 $odata=New-Profile;$other=Start-Shell $odata;[void](Wait-Engine $other $odata)
 Send-NativeCommand $p $data 'engine-update:restart'
 $exited=$p.WaitForExit(20000)
 $dir=Split-Path $data;$next=$null
 for($i=0;$i -lt 80 -and !$next;$i++){Start-Sleep -Milliseconds 250;$next=Get-CimInstance Win32_Process -Filter "Name='RaijinNative.exe'"|Where-Object{$_.ProcessId -ne $p.Id -and $_.CommandLine -and $_.CommandLine.Contains($data) -and $_.CommandLine -notlike '*--relaunch-after*'}|Select-Object -First 1}
 $np=if($next){Get-Process -Id $next.ProcessId -ErrorAction SilentlyContinue}
 if($np){$owned.Add(@{p=$np;data=$data})}
 $window=if($np){Wait-Window $np 30}else{[IntPtr]::Zero}
 Check 'Restart closes Raijin and starts it again on the same profile' ($exited -and $np -and $window -ne [IntPtr]::Zero) "exited=$exited next=$($next.ProcessId) args=$(if($next){$next.CommandLine.Substring([Math]::Max(0,$next.CommandLine.IndexOf('--')))})"
 $other.Refresh();Check 'an engine restart leaves windows of other profiles running' (!$other.HasExited) "exited=$($other.HasExited)"
 Stop-NativeFixture $other $odata
 if($np){for($i=0;$i -lt 40;$i++){try{Send-NativeCommand $np $data 'state';break}catch{Start-Sleep -Milliseconds 250}};$e=Wait-Engine $np $data
  Check 'after the restart the engine notice is gone' ($e.state -ne 'Ready') "state=$($e.state) version=$($e.version)"}
}catch{$failure=$_.Exception.Message}finally{
 foreach($o in $owned){try{if(!$o.p.HasExited){Stop-NativeFixture $o.p $o.data}}catch{}}
 foreach($o in $owned){$dir=Split-Path $o.data;Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($dir)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profiles, the real engine event registration and version, fixture stand-ins for a newer or months-old engine, MSAA menu names, Settings controls by id, and a real restart/relaunch of the owned window. A real runtime update arriving and Microsoft Edge Update being off are not produced.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output -Encoding UTF8
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
if($failure){throw $failure}
