[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[string[]]$Themes=@('Charge','Cloud'))
# The tab menu's "Move to space" submenu draws with Raijin's own themed rows (owner report 2026-11-28: it was a plain Windows menu, white
# frame and dark unreadable labels on a dark theme). Opens the real tab menu on the owned window (posted WM_RBUTTONUP on a tab), opens the
# submenu (posted to the owned menu window only), checks MSAA names and that the rows are owner-drawn and painted, and saves both menus per theme.
# Also opens the Kumo header's own menu and checks it is the same themed menu (owner report 2026-12-10).
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName Accessibility
Add-Type -ReferencedAssemblies Accessibility @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;using Accessibility;
public static class SpaceMenuProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid g,[MarshalAs(UnmanagedType.IUnknown)]out object o);
 public static IntPtr[] All(int pid,string cls){var list=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(256);GetClassNameW(h,b,256);if(p==pid&&b.ToString()==cls&&IsWindowVisible(h))list.Add(h);return true;},IntPtr.Zero);return list.ToArray();}
 public static string Names(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;var b=new StringBuilder();for(int i=1;i<=a.accChildCount;i++)b.Append(a.get_accName(i)+"\n");return b.ToString();}
 public static string Highlighted(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;for(int i=1;i<=a.accChildCount;i++){if(((int)a.get_accState(i)&0x84)!=0)return a.get_accName(i);}return "";}
}
'@
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-space-submenu-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 60 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw 'Fixture command timeout'};Start-Sleep -Milliseconds 400}
function Menus{@([SpaceMenuProbe]::All($p.Id,'#32768'))}
function Shot($h,$file){$r=[SpaceMenuProbe+R]::new();[void][SpaceMenuProbe]::GetWindowRect($h,[ref]$r);$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][SpaceMenuProbe]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save($file)}finally{$g.Dispose()};$b}
# Mean brightness of a bitmap and of its darkest/lightest tenth: a readable menu has clear contrast between text and background.
function Tone($b){$v=[Collections.Generic.List[double]]::new();for($x=2;$x -lt $b.Width-2;$x+=2){for($y=2;$y -lt $b.Height-2;$y+=2){$c=$b.GetPixel($x,$y);$v.Add(0.299*$c.R+0.587*$c.G+0.114*$c.B)}};$s=$v.ToArray();[array]::Sort($s);$n=$s.Length;@{mean=[math]::Round(($s|Measure-Object -Average).Average,1);dark=[math]::Round($s[[int]($n*0.05)],1);light=[math]::Round($s[[int]($n*0.95)],1);median=[math]::Round($s[[int]($n/2)],1)}}
$main=[IntPtr]::Zero
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 200}
 for($i=0;$i -lt 50 -and $main -eq 0;$i++){$all=[SpaceMenuProbe]::All($p.Id,'RaijinNativeShell');if($all.Count){$main=$all[0]}else{Start-Sleep -Milliseconds 100}}
 Check 'owned main window' ($main -ne 0) 'RaijinNativeShell'
 Cmd 'space-new:0:1:Test'
 foreach($theme in $Themes){
  Cmd "theme:$theme"
  # Find the tab: right-click positions along the tab strip (owned window only) until the tab menu opens.
  $menu=$null;$at=$null
  foreach($y in 18,24,30,36){foreach($x in (1..30|%{$_*20})){[void][SpaceMenuProbe]::PostMessageW($main,0x0205,[IntPtr]::Zero,[IntPtr](($y -shl 16) -bor $x));$m=$null;for($i=0;$i -lt 8 -and -not $m;$i++){Start-Sleep -Milliseconds 60;$m=(Menus)|Select-Object -First 1};if($m){if(([SpaceMenuProbe]::Names($m)) -match 'Move to Kumo'){$menu=$m;$at="$x,$y";break}else{[void][SpaceMenuProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 200}}};if($menu){break}}
  Check "[$theme] tab menu opens on the tab" ($null -ne $menu) "at=$at"
  # Highlight "Move to space" (first M; type-ahead) and open it with Right, both posted to the owned menu window.
  [void][SpaceMenuProbe]::PostMessageW($menu,0x0102,[IntPtr][int][char]'m',[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  $hl=[SpaceMenuProbe]::Highlighted($menu)
  if($hl -ne 'Move to Kumo'){[void][SpaceMenuProbe]::PostMessageW($menu,0x0102,[IntPtr][int][char]'m',[IntPtr]::Zero);Start-Sleep -Milliseconds 300;$hl=[SpaceMenuProbe]::Highlighted($menu)}
  Check "[$theme] Move to Kumo is highlighted" ($hl -eq 'Move to Kumo') $hl
  [void][SpaceMenuProbe]::PostMessageW($menu,0x0100,[IntPtr]0x27,[IntPtr]::Zero)
  $sub=$null;for($i=0;$i -lt 30 -and -not $sub;$i++){Start-Sleep -Milliseconds 100;$sub=(Menus)|?{$_ -ne $menu}|Select-Object -First 1}
  Check "[$theme] submenu opens" ($null -ne $sub) "menus=$((Menus).Count)"
  Start-Sleep -Milliseconds 300
  $names=([SpaceMenuProbe]::Names($sub) -split "`n"|%{$_.Trim()})
  Check "[$theme] submenu rows keep their accessible names" (($names -contains ('New Kumo'+[char]0x2026)) -and ($names -contains 'No Kumo') -and ($names -contains 'Test')) ($names -join '|')
  $mb=Shot $menu ([IO.Path]::ChangeExtension($Output,"$theme-menu.png"));$sb=Shot $sub ([IO.Path]::ChangeExtension($Output,"$theme-submenu.png"))
  $mt=Tone $mb;$st=Tone $sb;$mb.Dispose();$sb.Dispose()
  # The submenu's background (median tone) matches the themed tab menu's; its labels stand out from that background (some pixels far from
  # it), and no large patch differs from it (the old plain rows drew a white frame and a white first row on dark themes).
  $sb=[Drawing.Bitmap]::FromFile([IO.Path]::ChangeExtension($Output,"$theme-submenu.png"));$far=0;$total=0
  for($x=3;$x -lt $sb.Width-3;$x++){for($y=3;$y -lt $sb.Height-3;$y++){$c=$sb.GetPixel($x,$y);$total++;if([math]::Abs((0.299*$c.R+0.587*$c.G+0.114*$c.B)-$mt.median) -ge 80){$far++}}};$sb.Dispose()
  $share=[math]::Round(100.0*$far/[math]::Max(1,$total),2)
  Check "[$theme] submenu background matches the tab menu" ([math]::Abs($mt.median-$st.median) -le 12) "menu=$($mt|ConvertTo-Json -Compress) sub=$($st|ConvertTo-Json -Compress)"
  Check "[$theme] submenu labels are readable on the menu colour" ($share -ge 0.3 -and $share -le 12) "pixels far from the menu background: $share %"
  [void][SpaceMenuProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  # The Kumo header's own right-click menu (owner report 2026-12-10: it was a plain white system menu). Scan the strip, skipping tab menus.
  $kmenu=$null;$kat=$null
  foreach($y in 18,24,30,36){foreach($x in (1..30|%{$_*20})){[void][SpaceMenuProbe]::PostMessageW($main,0x0205,[IntPtr]::Zero,[IntPtr](($y -shl 16) -bor $x));$m=$null;for($i=0;$i -lt 8 -and -not $m;$i++){Start-Sleep -Milliseconds 60;$m=(Menus)|Select-Object -First 1};if($m){if(([SpaceMenuProbe]::Names($m)) -match 'Focus this Kumo'){$kmenu=$m;$kat="$x,$y";break}else{[void][SpaceMenuProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 200}}};if($kmenu){break}}
  Check "[$theme] Kumo menu opens on the Kumo header" ($null -ne $kmenu) "at=$kat"
  Start-Sleep -Milliseconds 300
  $kb=Shot $kmenu ([IO.Path]::ChangeExtension($Output,"$theme-kumo-menu.png"));$kt=Tone $kb;$kb.Dispose()
  $knames=([SpaceMenuProbe]::Names($kmenu) -split "`n"|%{$_.Trim()})
  Check "[$theme] Kumo menu rows keep their accessible names" (($knames -contains 'Focus this Kumo') -and ($knames -contains 'New tab in Kumo') -and ($knames -contains 'Remove Kumo (keep tabs)')) ($knames -join '|')
  Check "[$theme] Kumo menu background matches the tab menu" ([math]::Abs($mt.median-$kt.median) -le 12) "tab=$($mt|ConvertTo-Json -Compress) kumo=$($kt|ConvertTo-Json -Compress)"
  [void][SpaceMenuProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  Cmd state
  $state=Get-Content (Join-Path $data native-menu-style-state.txt) -Raw
  Check "[$theme] menus close and release their rows" ($state.Contains('active=0') -and $state -match 'draws=([1-9][0-9]*)') $state
 }
}catch{$failure=$_.Exception.Message}
finally{
 if($p -and !$p.HasExited){try{Stop-Process -Id $p.Id -Force}catch{}}
 [IO.File]::WriteAllText($Output,(@{suite='SpaceSubmenu';exe=$NativeExe;failure=$failure;checks=$checks}|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false))
}
"{0} pass / {1} fail {2}" -f @($checks|?{$_.success}).Count,@($checks|?{!$_.success}).Count,$failure
