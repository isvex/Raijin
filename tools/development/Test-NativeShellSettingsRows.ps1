[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public static class SettingsRowsProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool repaint);
 [DllImport("user32.dll")]public static extern int GetWindowLongW(IntPtr h,int i);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 public static IntPtr Owned(int pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(128);GetClassNameW(h,b,128);if(p==pid&&b.ToString()=="RaijinNativeShell"){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Control(IntPtr root,int id){IntPtr found=IntPtr.Zero;EnumChildWindows(root,(h,l)=>{if(GetDlgCtrlID(h)==id){found=h;return false;}return true;},IntPtr.Zero);return found;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$main=[IntPtr]::Zero
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-settings-rows-'+[guid]::NewGuid().ToString('N'))
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $script:data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Fixture timeout: $text"};Start-Sleep -Milliseconds 250}
function Page-State{Cmd state;Get-Content (Join-Path $script:data native-settings-state.txt) -Raw}
function Click($id){$h=[SettingsRowsProbe]::Control($script:main,$id);if($h -eq 0){throw "Missing control $id"};[void][SettingsRowsProbe]::SendMessageW($h,0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 200}
function Select-Choice($id,$choice){$h=[SettingsRowsProbe]::Control($script:main,$id);[void][SettingsRowsProbe]::SendMessageW($h,0x14E,[IntPtr]$choice,[IntPtr]::Zero);[void][SettingsRowsProbe]::SendMessageW([SettingsRowsProbe]::GetParent($h),0x111,[IntPtr](0x10000+$id),$h);Start-Sleep -Milliseconds 200}
function Prefs{Get-Content (Join-Path $script:data native-preferences.v1) -Raw -Encoding UTF8} # theme names such as Raijū are UTF-8
function Capture($tag){$r=[SettingsRowsProbe+R]::new();[void][SettingsRowsProbe]::GetWindowRect($script:main,[ref]$r);$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][SettingsRowsProbe]::PrintWindow($script:main,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save([IO.Path]::ChangeExtension($Output,$tag+'.png'))}finally{$g.Dispose();$b.Dispose()}}
function Launch($private){$script:data=Join-Path $work 'profile';[void][IO.Directory]::CreateDirectory($script:data);$args=@('--data-dir',('"'+$script:data+'"'),'--test-open-file','--test-eager-home');if($private){$args+='--inprivate'};$script:p=Start-Process $NativeExe -ArgumentList $args -PassThru;for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $script:data profile-checks.txt));$i++){Start-Sleep -Milliseconds 150};$script:main=[IntPtr]::Zero;for($i=0;$i -lt 100 -and $script:main -eq [IntPtr]::Zero;$i++){Start-Sleep -Milliseconds 100;$script:main=[SettingsRowsProbe]::Owned($script:p.Id)};if($script:main -eq [IntPtr]::Zero){throw 'Owned browser unavailable.'}}
function Stop-Browser{if($script:p){Stop-NativeFixture $script:p $script:data;[void]$script:p.WaitForExit(15000);$script:p=$null}}
try{
 Launch $false
 $ready=$false;for($i=0;$i -lt 80 -and !$ready;$i++){Cmd state;$ready=(Get-Content (Join-Path $data native-state.txt) -Raw) -match 'document=[1-9][0-9]*;';Start-Sleep -Milliseconds 100};if(!$ready){throw 'Initial owned WebView document never committed.'}
 Cmd settings
 $state=Page-State
 Check 'new Settings options fit inside the native page' ($state.Contains('controls=117;controlsFit=true')) $state
 foreach($id in @(313,216,362,372)){ $h=[SettingsRowsProbe]::Control($main,$id);Check "switch $id retains a standard auto-checkbox" (([SettingsRowsProbe]::GetWindowLongW($h,-16) -band 15) -eq 3) 'system checkbox keyboard/accessibility state'}
 Check 'sleep is on and ask where to save is off by default (owner, 2026-12-17)' (([int64][SettingsRowsProbe]::SendMessageW([SettingsRowsProbe]::Control($main,362),0xF0,0,0) -eq 1) -and ([int64][SettingsRowsProbe]::SendMessageW([SettingsRowsProbe]::Control($main,372),0xF0,0,0) -eq 0)) 'sleep on, ask where to save off'
 $rows=@(@(301,302,303),@(304,305,306),@(370,371,372),@(311,312,313),@(360,361,362),@(363,364,365),@(331,332,333),@(334,335,336),@(212,214,215),@(341,342,216),@(343,344,0))
 foreach($size in @(@(800,560),@(1100,800),@(1600,1000))){
  [void][SettingsRowsProbe]::MoveWindow($main,20,20,$size[0],$size[1],$true)
  $fit=$true;$why=@();$shown=-1
  # Settings shows one page at a time: check each row on its own page (General 1, Startup 2, Privacy & security 3, About 6).
  foreach($row in $rows){$pageOf=@{301=1;304=1;311=2;360=2;363=2;331=3;334=3;370=1;212=6;341=6;343=6}[$row[0]];if($pageOf -ne $shown){Cmd "settings-page:$pageOf";Cmd 'settings-scroll:0';$shown=$pageOf;$previous=0}$label=[SettingsRowsProbe+R]::new();$desc=[SettingsRowsProbe+R]::new();[void][SettingsRowsProbe]::GetWindowRect([SettingsRowsProbe]::Control($main,$row[0]),[ref]$label);[void][SettingsRowsProbe]::GetWindowRect([SettingsRowsProbe]::Control($main,$row[1]),[ref]$desc)
   if($label.T -lt $previous -or $label.B -gt $desc.T){$fit=$false;$why+="vertical $($row[0])"};$previous=$desc.B
   if($row[2]){$control=[SettingsRowsProbe+R]::new();[void][SettingsRowsProbe]::GetWindowRect([SettingsRowsProbe]::Control($main,$row[2]),[ref]$control);if($label.Rt -gt $control.L -or $desc.Rt -gt $control.L){$fit=$false;$why+="horizontal $($row[0])"}}
  }
  Check "all settings rows avoid text/control overlap at $($size[0])x$($size[1])" $fit ($why -join ',')
  Capture ("size-"+$size[0])
 }
 # All category panes and their visible group headings are native controls.
 $headings=@(@(785,786),@(780,781,782),@(783,784),@(787,788),@(789),@(790),@(791,792))
 foreach($size in @(@(800,560),@(1450,900))){
  [void][SettingsRowsProbe]::MoveWindow($main,20,20,$size[0],$size[1],$true)
  for($category=0;$category -lt $headings.Count;$category++){
   Cmd "settings-page:$category";$state=Page-State
   $visible=@(780..792 | Where-Object {[SettingsRowsProbe]::IsWindowVisible([SettingsRowsProbe]::Control($main,$_))})
   Check "category $category shows its own group headings and fits at $($size[0]) px" ($state.Contains('controlsFit=true') -and $state.Contains('horizontalScroll=false') -and ($visible -join ',') -eq ($headings[$category] -join ',')) ($visible -join ',')
   if($size[0] -eq 1450 -or $category -eq 1){Capture "category-$category-width-$($size[0])"}
  }
 }
 Cmd 'settings-page:2';Select-Choice 365 0;Check 'sleep delay saves immediately' ((Prefs).Contains("sleepAfterMinutes=1`n")) '1 minute selected'
 Click 362;Check 'disabling sleep also disables its delay control immediately' (![SettingsRowsProbe]::IsWindowEnabled([SettingsRowsProbe]::Control($main,365)) -and (Prefs).Contains("sleepTabs=false`n")) 'no Apply'
 Cmd 'suspend:0';Cmd state;Check 'sleep disabled prevents background suspension' ((Get-Content (Join-Path $data native-state.txt) -Raw) -notmatch 'sleeping=true') 'real suspension entry point remains gated'
 Click 362;Cmd 'suspend:0';$sleeping=$false
 for($i=0;$i -lt 40 -and !$sleeping;$i++){Cmd state;$sleeping=(Get-Content (Join-Path $data native-state.txt) -Raw) -match 'sleeping=true';Start-Sleep -Milliseconds 100}
 Check 'enabled sleep suspends the actual hidden WebView' $sleeping 'engine TrySuspend completion'
 Click 362;Cmd state;Check 'disabling sleep resumes existing sleepers' ((Get-Content (Join-Path $data native-state.txt) -Raw) -notmatch 'sleeping=true') 'engine Resume and state readback'
 Cmd 'settings-page:1';Check 'General exposes the file save-location preference' ([SettingsRowsProbe]::IsWindowVisible([SettingsRowsProbe]::Control($main,372))) 'visible native switch under General'
 Capture general
 Click 372;Check 'save-location choice saves immediately' ((Prefs).Contains("askWhereToSave=true`n")) 'no Apply'
 Cmd 'settings-page:0';Click 113;Check 'choosing a browser theme in Settings saves it at once (no Apply)' ((Prefs).Contains("theme=Thunder`n")) 'Thunder radio'
 $unsaved=@();foreach($id in 114,117,118,133,134,135,136,137){Click $id;$want=@{114='Raijū';117='Arashi';118='Inazuma';133='Oni';134='Cloud';135='Fūjin';136='Washi';137='Sakura'}[$id];if(-not (Prefs).Contains("theme=$want`n")){$unsaved+="$id=$want"}}
 Check 'every theme radio in Settings applies and saves its theme' ($unsaved.Count -eq 0) ($unsaved -join ',')
 Click 112;Check 'choosing Charge again saves it at once' ((Prefs).Contains("theme=Charge`n")) 'Charge radio'
 Stop-Browser
 # A loaded nonstandard but valid delay remains selectable and persists unmodified.
 $file=Join-Path (Join-Path $work profile) native-preferences.v1
 [IO.File]::WriteAllText($file,([IO.File]::ReadAllText($file).Replace('sleepAfterMinutes=1','sleepAfterMinutes=7')))
 Launch $false;Cmd settings;Cmd state;$pstate=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 $combo=[SettingsRowsProbe]::Control($main,365);$sel=[int64][SettingsRowsProbe]::SendMessageW($combo,0x147,0,0);$minutes=[int64][SettingsRowsProbe]::SendMessageW($combo,0x150,[IntPtr]$sel,0)
 Check 'restart restores sleep/save choices and a custom delay' ($minutes -eq 7 -and $pstate.Contains('sleepTabs=false;sleepAfterMinutes=7;askWhereToSave=true')) ("selected=$sel minutes=$minutes; "+$pstate)
 Stop-Browser;$before=(Get-FileHash $file).Hash
 Launch $true;Cmd settings;Cmd 'settings-page:2';Click 362;Select-Choice 365 0;Cmd 'settings-page:1';Click 372;Cmd state
 $private=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'private edits apply in memory without changing normal preferences' ($private.Contains('sleepTabs=true;sleepAfterMinutes=1;askWhereToSave=false') -and (Get-FileHash $file).Hash -eq $before) $private
 Check 'private restore control remains disabled' (![SettingsRowsProbe]::IsWindowEnabled([SettingsRowsProbe]::Control($main,313))) 'private windows never save sessions'
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned native checkbox/combo actions, row HWND bounds at three window sizes, actual WebView suspension/resume, restart/custom delay and private persistence isolation. No global keyboard input or personal profile.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
