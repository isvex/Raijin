[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[string]$Theme='Charge')
# No menu Windows draws itself (owner, 2026-12-10): native_menus.rs turns each one into a Raijin menu. On an owned window only, this posts the
# input that would open Windows' own menus and checks a Raijin (owner-drawn, themed) menu opens instead, or none where Edge has none:
# the window menu (right-click on the tab strip's title area, Alt+Space, Shift+right-click on the taskbar button), a text box in the main window (find bar) and in a modal dialog
# (Kumo name), a scrollbar's menu, and the address bar keeping its own menu (Paste and go). Each menu is saved as a picture.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName Accessibility
Add-Type -ReferencedAssemblies Accessibility @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;using Accessibility;
public static class NativeMenuProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr p,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid g,[MarshalAs(UnmanagedType.IUnknown)]out object o);
 static string Cls(IntPtr h){var b=new StringBuilder(64);GetClassNameW(h,b,64);return b.ToString();}
 public static IntPtr[] All(int pid,string cls){var list=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&Cls(h)==cls&&IsWindowVisible(h))list.Add(h);return true;},IntPtr.Zero);return list.ToArray();}
 public static IntPtr[] Edits(int pid){var list=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)){EnumChildWindows(h,(c,x)=>{if(Cls(c)=="Edit"&&IsWindowVisible(c))list.Add(c);return true;},IntPtr.Zero);}return true;},IntPtr.Zero);return list.ToArray();}
 public static string Names(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;var b=new StringBuilder();for(int i=1;i<=a.accChildCount;i++)b.Append(a.get_accName(i)+"\n");return b.ToString();}
}
'@
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-menus-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok -and -not $script:failure){$script:failure="Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 60 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw 'Fixture command timeout'};Start-Sleep -Milliseconds 400}
function Menus{@([NativeMenuProbe]::All($p.Id,'#32768'))}
function WaitMenu{$m=$null;for($i=0;$i -lt 20 -and -not $m;$i++){Start-Sleep -Milliseconds 100;$m=(Menus)|Select-Object -First 1};$m}
function CloseMenus{[void][NativeMenuProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);foreach($m in Menus){[void][NativeMenuProbe]::PostMessageW($m,0x0100,[IntPtr]0x1B,[IntPtr]::Zero)};Start-Sleep -Milliseconds 400}
function Shot($h,$name){$r=[NativeMenuProbe+R]::new();[void][NativeMenuProbe]::GetWindowRect($h,[ref]$r);$b=[Drawing.Bitmap]::new([math]::Max(1,$r.Rt-$r.L),[math]::Max(1,$r.B-$r.T));$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][NativeMenuProbe]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save([IO.Path]::ChangeExtension($Output,"$name.png"))}finally{$g.Dispose()};$b}
function Median($b){$v=[Collections.Generic.List[double]]::new();for($x=2;$x -lt $b.Width-2;$x+=2){for($y=2;$y -lt $b.Height-2;$y+=2){$c=$b.GetPixel($x,$y);$v.Add(0.299*$c.R+0.587*$c.G+0.114*$c.B)}};$s=$v.ToArray();[array]::Sort($s);[math]::Round($s[[int]($s.Length/2)],1)}
function State{Cmd state;Get-Content (Join-Path $data native-menu-style-state.txt) -Raw}
# A Raijin menu: the expected rows by accessible name, owner-drawn (the shell counted its draws) and on the theme's menu colour.
function Expect($label,$menu,$names,$counter,[scriptblock]$before={}){
 Check "$label opens a menu" ($null -ne $menu) "menus=$((Menus).Count)"
 if(-not $menu){return}
 Start-Sleep -Milliseconds 300
 $got=([NativeMenuProbe]::Names($menu) -split "`n"|%{$_.Trim()}|?{$_})
 $b=Shot $menu ($label -replace '[^A-Za-z]+','-');$tone=Median $b;$b.Dispose()
 Check "$label is Raijin's menu ($($names -join ', '))" (@($names|?{$got -notcontains $_}).Count -eq 0 -and $got.Count -eq $names.Count) ($got -join '|')
 Check "$label is on the theme's menu colour" ([math]::Abs($tone-$script:menuTone) -le 12) "median=$tone tab-menu=$($script:menuTone)"
 CloseMenus
 & $before
 $s=State;Check "$label was drawn by Raijin" ($s -match "$counter=([1-9])" -and $s.Contains('active=0')) ($s -replace "`n",' ')
}
$main=[IntPtr]::Zero
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 200}
 for($i=0;$i -lt 50 -and $main -eq 0;$i++){$all=[NativeMenuProbe]::All($p.Id,'RaijinNativeShell');if($all.Count){$main=$all[0]}else{Start-Sleep -Milliseconds 100}}
 Check 'owned main window' ($main -ne 0) 'RaijinNativeShell'
 Cmd "theme:$Theme"
 Cmd 'space-new:0:1:Test'
 # Reference colour: the tab menu (already Raijin's), opened by scanning the strip.
 $tab=$null;foreach($y in 18,24,30,36){foreach($x in (1..30|%{$_*20})){[void][NativeMenuProbe]::PostMessageW($main,0x0205,[IntPtr]::Zero,[IntPtr](($y -shl 16) -bor $x));$m=WaitMenu;if($m){if(([NativeMenuProbe]::Names($m)) -match 'Move to Kumo'){$tab=$m;break}else{CloseMenus}}};if($tab){break}}
 Check 'tab menu opens (reference colour)' ($null -ne $tab) ''
 Start-Sleep -Milliseconds 300;$b=Shot $tab 'reference-tab-menu';$script:menuTone=Median $b;$b.Dispose();CloseMenus
 $r=[NativeMenuProbe+R]::new();[void][NativeMenuProbe]::GetWindowRect($main,[ref]$r);$pt=[IntPtr]((($r.T+20) -shl 16) -bor (($r.Rt-400) -band 0xffff))
 # 1. Right-click on the title area (HTCAPTION) of the main window.
 [void][NativeMenuProbe]::PostMessageW($main,0x00A5,[IntPtr]2,$pt)
 Expect 'title-area right-click' (WaitMenu) @('Restore','Move','Size','Minimize','Maximize','Close') 'window-menus'
 # 2. Alt+Space (WM_SYSKEYDOWN with the Alt context bit).
 [void][NativeMenuProbe]::PostMessageW($main,0x0104,[IntPtr]0x20,[IntPtr]0x20390001)
 Expect 'Alt+Space' (WaitMenu) @('Restore','Move','Size','Minimize','Maximize','Close') 'window-menus'
 # 2b. Shift+right-click on the taskbar button (Windows sends WM_POPUPSYSTEMMENU).
 [void][NativeMenuProbe]::PostMessageW($main,0x0313,[IntPtr]::Zero,$pt)
 Expect 'taskbar window menu' (WaitMenu) @('Restore','Move','Size','Minimize','Maximize','Close') 'window-menus'
 # 3. A text box in the main window: the find bar.
 Cmd 'find-bar:open';Cmd 'find-bar:type:raijin'
 $address=$null;$find=$null;foreach($e in [NativeMenuProbe]::Edits($p.Id)){if([NativeMenuProbe]::GetParent($e) -eq $main){$address=$e}else{$find=$e}}
 Check 'find bar text box found' ($null -ne $find) "edits=$(@([NativeMenuProbe]::Edits($p.Id)).Count)"
 if($find){[void][NativeMenuProbe]::PostMessageW($find,0x0205,[IntPtr]::Zero,[IntPtr]((8 -shl 16) -bor 8));Expect 'find bar right-click' (WaitMenu) @('Undo','Cut','Copy','Paste','Delete','Select all') 'text-menus'}
 # 4. The same text box by keyboard (Menu key), and a scrollbar right-click (HTVSCROLL) opens nothing.
 if($find){[void][NativeMenuProbe]::PostMessageW($find,0x0100,[IntPtr]0x5D,[IntPtr]1);[void][NativeMenuProbe]::PostMessageW($find,0x0101,[IntPtr]0x5D,[IntPtr]0xC0000001);Expect 'find bar Menu key' (WaitMenu) @('Undo','Cut','Copy','Paste','Delete','Select all') 'text-menus'
  [void][NativeMenuProbe]::PostMessageW($find,0x00A5,[IntPtr]7,$pt);$m=WaitMenu;Check 'a scrollbar right-click opens no menu' ($null -eq $m) "menus=$((Menus).Count)";CloseMenus}
 Cmd 'find-bar:close'
 # 5. The address bar keeps its own menu.
 if($address){[void][NativeMenuProbe]::PostMessageW($address,0x0205,[IntPtr]::Zero,[IntPtr]((8 -shl 16) -bor 8));$m=WaitMenu;$n=if($m){[NativeMenuProbe]::Names($m)}else{''};Check 'the address bar keeps its own menu (Paste and go)' ($n -match 'Paste and go') ($n -replace "`n",'|');CloseMenus}
 # 6. A text box in a modal dialog: the Kumo name field.
 Cmd 'space-edit-dialog:0';Start-Sleep -Milliseconds 600
 $dialogEdit=$null;foreach($e in [NativeMenuProbe]::Edits($p.Id)){if($e -ne $address -and $e -ne $find){$dialogEdit=$e}}
 Check 'Kumo dialog text box found' ($null -ne $dialogEdit) ''
 if($dialogEdit){[void][NativeMenuProbe]::PostMessageW($dialogEdit,0x0205,[IntPtr]::Zero,[IntPtr]((8 -shl 16) -bor 8));Expect 'Kumo dialog text box right-click' (WaitMenu) @('Undo','Cut','Copy','Paste','Delete','Select all') 'text-menus' {[void][NativeMenuProbe]::PostMessageW($dialogEdit,0x0100,[IntPtr]0x1B,[IntPtr]1);Start-Sleep -Milliseconds 800}} # the dialog closes before the state is read
}catch{$failure="$($_.Exception.Message)"}
finally{
 if($p -and !$p.HasExited){try{Stop-Process -Id $p.Id -Force}catch{}}
 [IO.File]::WriteAllText($Output,(@{suite='NativeMenus';exe=$NativeExe;failure=$failure;checks=$checks}|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
 if(Test-Path $data){Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue}
}
"{0} pass / {1} fail {2}" -f @($checks|?{$_.success}).Count,@($checks|?{!$_.success}).Count,$failure
if($failure){exit 1}
