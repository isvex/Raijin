[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$compatOptions=if($PSVersionTable.PSVersion.Major -ge 6){@{CompilerOptions='/nowarn:1701'}}else{@{}} # PowerShell 7 only; Windows PowerShell 5.1 has no -CompilerOptions
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -AssemblyName Accessibility
Add-Type -ReferencedAssemblies Accessibility @compatOptions @'
using System;using System.Text;using System.Runtime.InteropServices;using Accessibility;
public static class MenuStyleProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("gdi32.dll")]static extern IntPtr CreateRectRgn(int l,int t,int r,int b);
 [DllImport("gdi32.dll")]static extern bool DeleteObject(IntPtr h);
 [DllImport("user32.dll")]static extern int GetWindowRgn(IntPtr h,IntPtr r);
 [DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int a,out int v,int s);public static bool Rounded(IntPtr h){int corner;if(DwmGetWindowAttribute(h,33,out corner,4)==0&&corner==2)return true;var r=CreateRectRgn(0,0,0,0);try{return GetWindowRgn(h,r)==3;}finally{DeleteObject(r);}}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid g,[MarshalAs(UnmanagedType.IUnknown)]out object o);
 public static IntPtr Owned(int pid,string cls){IntPtr result=IntPtr.Zero;int count=0;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(256);GetClassNameW(h,b,256);if(p==pid&&b.ToString()==cls&&IsWindowVisible(h)){result=h;count++;}return true;},IntPtr.Zero);if(count>1)throw new Exception("Ambiguous owned window");return result;}
 public static int Count(int pid,string cls){int count=0;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var b=new StringBuilder(256);GetClassNameW(h,b,256);if(p==pid&&b.ToString()==cls&&IsWindowVisible(h))count++;return true;},IntPtr.Zero);return count;}
 // The highlighted menu row as MSAA reports it (focused or hot-tracked).
 public static string Highlighted(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o)<0)return "";var a=(IAccessible)o;for(int i=1;i<=a.accChildCount;i++){if(((int)a.get_accState(i)&0x84)!=0)return a.get_accName(i);}return "";}
 public static string Names(IntPtr h){var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");object o;int hr=AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o);if(hr<0)throw new Exception("MSAA "+hr);var a=(IAccessible)o;var b=new StringBuilder();for(int i=1;i<=a.accChildCount;i++)b.Append(a.get_accName(i)+"\n");return b.ToString();}

}
'@
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-menu-style-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Save-Owned($h,$file){$rect=[MenuStyleProbe+R]::new();[void][MenuStyleProbe]::GetWindowRect($h,[ref]$rect);$b=[Drawing.Bitmap]::new($rect.Rt-$rect.L,$rect.B-$rect.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][MenuStyleProbe]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save($file)}finally{$g.Dispose();$b.Dispose()}}
function Cmd($text){$f=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 60 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw 'Fixture command timeout'};Start-Sleep -Milliseconds 400}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 200}
 $main=[MenuStyleProbe]::Owned($p.Id,'RaijinNativeShell');Check 'owned main window starts with protected engine' ($main -ne 0 -and (Test-Path (Join-Path $data profile-checks.txt))) 'actual profile readbacks'
 Cmd menu-open;$menu=[IntPtr]::Zero;for($i=0;$i -lt 30 -and $menu -eq 0;$i++){$menu=[MenuStyleProbe]::Owned($p.Id,'#32768');Start-Sleep -Milliseconds 100}
 Check 'main menu uses the Windows menu window' ($menu -ne 0) 'owned #32768'
 Check 'menu outer frame is rounded' ([MenuStyleProbe]::Rounded($menu)) 'Windows 11 rounded corners (or a rounded region on Windows 10) on the owned menu'
 $names=[MenuStyleProbe]::Names($menu);Check 'owner-drawn labels remain exposed through MSAA' ($names.Contains('New tab') -and $names.Contains('Settings') -and -not $names.Contains('More tools')) $names
 $expected="New tab`nNew private window`nReopen closed tab`nBookmarks`nHistory`nDownloads`nWebsite dark mode`nTab layout`nExtensions`nFull screen`nPrint`nSettings"
 Check 'main menu preserves ordering and exposes Full screen without visible shortcut hints' ((($names -split "`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ }) -join "`n") -eq $expected -and ($names.Trim() -split "`n" | Where-Object { -not $_.Trim() }).Count -eq 3) $names # Three group dividers (empty names) between the four groups
 Save-Owned $menu ([IO.Path]::ChangeExtension($Output,'menu.png'))
 # Type-ahead (characters posted to the owned menu window only): a repeated first letter cycles through its matches.
 $typed=foreach($n in 1..3){[void][MenuStyleProbe]::PostMessageW($menu,0x0102,[IntPtr][int][char]'n',[IntPtr]::Zero);Start-Sleep -Milliseconds 300;[MenuStyleProbe]::Highlighted($menu)}
 Check 'a repeated letter cycles through the matching menu items' (($typed -join '|') -eq 'New tab|New private window|New tab') ($typed -join '|')
 # A unique letter on a submenu row opens the submenu (theme-coloured chevron, no system arrow).
 [void][MenuStyleProbe]::PostMessageW($menu,0x0102,[IntPtr][int][char]'t',[IntPtr]::Zero);for($i=0;$i -lt 20 -and [MenuStyleProbe]::Count($p.Id,'#32768') -lt 2;$i++){Start-Sleep -Milliseconds 100}
 # Diagnostics only (the assertion is unchanged): if the submenu did not open within 2 s, record what the menu highlighted and whether it opened
 # LATER (a late open is a timing flake of the harness's 2 s poll; no open at all would be a product defect).
 $cnt=[MenuStyleProbe]::Count($p.Id,'#32768');$diag='';if($cnt -lt 2){$hl=[MenuStyleProbe]::Highlighted($menu);for($i=0;$i -lt 30 -and [MenuStyleProbe]::Count($p.Id,'#32768') -lt 2;$i++){Start-Sleep -Milliseconds 100};$diag=" highlighted=[$hl] countAfter3sMore=$([MenuStyleProbe]::Count($p.Id,'#32768'))"}
 Check 'a unique letter opens the Tab layout submenu' ($cnt -eq 2) "menus=$cnt$diag"
 Save-Owned $menu ([IO.Path]::ChangeExtension($Output,'menu-submenu.png'))
 [void][MenuStyleProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Cmd state
 $state=Get-Content (Join-Path $data native-menu-style-state.txt) -Raw
 Check 'real menu measures and paints styled rows' ($state -match 'measures=([1-9][0-9]*)' -and $state -match 'draws=([1-9][0-9]*)') $state
 Check 'menu closes and releases its active item registry' ($state.Contains('active=0')) $state
 $gdiBefore=[int]([regex]::Match((Get-Content (Join-Path $data native-settings-state.txt) -Raw),'gdi=(\d+)').Groups[1].Value)
 foreach($cycle in 1..3){Cmd menu-open;[void][MenuStyleProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Cmd state}
 $gdiAfter=[int]([regex]::Match((Get-Content (Join-Path $data native-settings-state.txt) -Raw),'gdi=(\d+)').Groups[1].Value)
 Check 'repeated styled menus release GDI objects' ($gdiAfter -le $gdiBefore+2) "before=$gdiBefore after=$gdiAfter"
 Cmd 'menu-command:32';Cmd state;$prefs=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'Tabs on the side selects vertical layout' ($prefs.Contains('verticalTabs=true')) $prefs
 Cmd 'menu-command:31';Cmd state;$prefs=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'Tabs on top selects horizontal layout' ($prefs.Contains('verticalTabs=false')) $prefs
 Cmd 'menu-command:30';Cmd state;$popup=Get-Content (Join-Path $data native-popup-state.txt) -Raw
 Check 'Website dark mode menu action opens its settings popup' ($popup.Contains('open=true;kind=dark')) $popup
 Cmd 'popup:close'
 Cmd downloads-keyboard;$download=[MenuStyleProbe]::Owned($p.Id,'RaijinDownloads');Check 'Downloads panel opens' ($download -ne 0) 'owned popup'
 Save-Owned $download ([IO.Path]::ChangeExtension($Output,'downloads.png'))
 Cmd state;$state=Get-Content (Join-Path $data native-downloads-state.txt) -Raw
 Check 'Downloads heading selects the WPF fallback font in its actual paint path' ($state.Contains('headingFace=Segoe UI')) $state
 $first=$state;[void][MenuStyleProbe]::PostMessageW($download,0x100,[IntPtr]0x28,[IntPtr]::Zero);Start-Sleep -Milliseconds 300;Cmd state
 $state=Get-Content (Join-Path $data native-downloads-state.txt) -Raw;Check 'empty Downloads exposes Open Downloads, then Close, in keyboard navigation' ($first.Contains('focus=Open Downloads') -and $state.Contains('focus=Close')) $state
 [void][MenuStyleProbe]::PostMessageW($download,0x100,[IntPtr]13,[IntPtr]::Zero);Start-Sleep -Milliseconds 400;Cmd state
 $state=Get-Content (Join-Path $data native-downloads-state.txt) -Raw;Check 'Enter on Close dismisses Downloads' ($state.StartsWith('panel=false')) $state
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p){[void][MenuStyleProbe]::SendMessageW($main,0x1F,[IntPtr]::Zero,[IntPtr]::Zero);Stop-NativeFixture $p $data}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure;scope='Owned visible windows, actual Windows owner-draw callbacks/MSAA menu order/names, fixture dispatch of layout and dark-popup commands, empty Downloads Close keyboard behavior and owned-window PrintWindow images. Submenu pointer/arrow selection and screen-reader speech not driven; no permission prompts acted on or full visual parity claim.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
