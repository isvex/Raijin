[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing,Accessibility
$compat=if($PSVersionTable.PSVersion.Major -ge 6){@{CompilerOptions='/nowarn:1701'}}else{@{}}
Add-Type -ReferencedAssemblies Accessibility @compat @'
using System;using System.Runtime.InteropServices;using Accessibility;
public static class ChromeLayoutProbe {
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int command);
 [DllImport("user32.dll")]public static extern bool IsZoomed(IntPtr h);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern uint GetGuiResources(IntPtr h,uint flags);
 [DllImport("user32.dll")]static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,ref R l);
 public static void RefreshDpi(IntPtr h){R r;if(GetWindowRect(h,out r)){uint d=GetDpiForWindow(h);SendMessageW(h,0x02E0,(IntPtr)((d<<16)|d),ref r);}}
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool ClientToScreen(IntPtr h,ref P p);
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid iid,[MarshalAs(UnmanagedType.Interface)]out object o);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [StructLayout(LayoutKind.Sequential)]public struct P{public int X,Y;}
 static IAccessible Root(IntPtr h){object o;var iid=new Guid("618736e0-3c3d-11cf-810c-00aa00389b71");if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref iid,out o)<0)throw new Exception("MSAA unavailable");return (IAccessible)o;}
 public static bool Action(IntPtr h,string name){var a=Root(h);for(int i=1;i<=a.accChildCount;i++){if(a.get_accName(i)==name){a.accDoDefaultAction(i);return true;}}return false;}
 public static bool TabsInside(IntPtr h,int left,int right){var p=new P();ClientToScreen(h,ref p);var a=Root(h);int count=0;for(int i=1;i<=a.accChildCount;i++){if(Convert.ToInt32(a.get_accRole(i))==0x25){int x,y,w,z;a.accLocation(out x,out y,out w,out z,i);if(w<=0||x<p.X+left||x+w>p.X+right)return false;count++;}}return count>0;}
 public static void Middle(IntPtr h,int x,int y){var pt=(IntPtr)((y<<16)|(x&65535));PostMessageW(h,0x200,IntPtr.Zero,pt);System.Threading.Thread.Sleep(60);PostMessageW(h,0x207,(IntPtr)16,pt);PostMessageW(h,0x208,IntPtr.Zero,pt);}public static void Click(IntPtr h,int x,int y){var pt=(IntPtr)((y<<16)|(x&65535));PostMessageW(h,0x200,IntPtr.Zero,pt);System.Threading.Thread.Sleep(60);PostMessageW(h,0x201,(IntPtr)1,pt);PostMessageW(h,0x202,IntPtr.Zero,pt);}
}
'@
$checks=[Collections.Generic.List[object]]::new();$running=[Collections.Generic.List[object]]::new();$failure=$null
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-chrome-'+[guid]::NewGuid().ToString('N'))
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$text){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText(($f+'.tmp'),$text);Move-Item -LiteralPath ($f+'.tmp') -Destination $f -Force;for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $text"};Start-Sleep -Milliseconds 150}
function Parse($line){$m=@{};foreach($part in $line -split ';'){$k,$v=$part -split '=',2;$m[$k]=$v};$m}
function State($o){Cmd $o state;$l=@(Get-Content (Join-Path $o.data native-chrome-state.txt));@{head=(Parse $l[0]);tabs=@($l|Where-Object {$_ -like 'tab=*'}|ForEach-Object {Parse $_})}}
function Rect($text){,@($text -split ','|ForEach-Object {[int]$_})}
function Capture($o,$name){$r=[ChromeLayoutProbe+R]::new();[void][ChromeLayoutProbe]::GetWindowRect($o.h,[ref]$r);$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{[void][ChromeLayoutProbe]::PrintWindow($o.h,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save([IO.Path]::ChangeExtension($Output,$name+'.png'))}finally{$g.Dispose();$b.Dispose()}}
function Check-MaximizedCorner($o) {
    [void][ChromeLayoutProbe]::ShowWindow($o.h,3)
    Start-Sleep -Milliseconds 400 # Capture the stable frame after Windows' maximize animation.
    Cmd $o state
    if(![ChromeLayoutProbe]::IsZoomed($o.h)){throw 'Owned window did not maximize'}
    $edge=[int][Math]::Ceiling(8*[ChromeLayoutProbe]::GetDpiForWindow($o.h)/96.0)
    $outer=[ChromeLayoutProbe+R]::new();$origin=[ChromeLayoutProbe+P]::new()
    if(![ChromeLayoutProbe]::GetWindowRect($o.h,[ref]$outer) -or ![ChromeLayoutProbe]::ClientToScreen($o.h,[ref]$origin)){throw 'Owned window bounds unavailable'}
    $left=$origin.X-$outer.L;$top=$origin.Y-$outer.T
    $image=[Drawing.Bitmap]::new($outer.Rt-$outer.L,$outer.B-$outer.T)
    $graphics=[Drawing.Graphics]::FromImage($image)
    try {
        $dc=$graphics.GetHdc()
        try {$captured=[ChromeLayoutProbe]::PrintWindow($o.h,$dc,2)} finally {$graphics.ReleaseHdc($dc)}
        $background=$image.GetPixel($left+$edge,$top)
        $contrastPixels=0
        for($y=0;$y -lt $edge;$y++){
            for($x=0;$x -lt $edge;$x++){
                $pixel=$image.GetPixel($left+$x,$top+$y)
                if([Math]::Abs($pixel.R-$background.R) -gt 12 -or [Math]::Abs($pixel.G-$background.G) -gt 12 -or [Math]::Abs($pixel.B-$background.B) -gt 12){$contrastPixels++}
            }
        }
        $brightness=$background.GetBrightness()
        if($contrastPixels -ne 0){$image.Save([IO.Path]::ChangeExtension($Output,'corner.png'))}
        Check 'hidden toolbar icons leave the maximized title corner clean' ($captured -and $brightness -gt 0.02 -and $brightness -lt 0.4 -and $contrastPixels -eq 0) ('contrasting pixels={0}; background={1:X8}' -f $contrastPixels,$background.ToArgb())
    } finally {$graphics.Dispose();$image.Dispose()}
}
function Start-Owned($private,$name){$data=Join-Path $work $(if($name){$name}elseif($private){'private'}else{'normal'});[void][IO.Directory]::CreateDirectory($data);$a=@('--data-dir',('"'+$data+'"'),'--test-open-file');if($private){$a+='--private'};$p=Start-Process $NativeExe -ArgumentList $a -PassThru;$o=@{p=$p;data=$data;h=[IntPtr]::Zero};$running.Add($o);for($i=0;$i -lt 100;$i++){$p.Refresh();if($p.MainWindowHandle -ne 0){break};Start-Sleep -Milliseconds 100};$owner=0;[void][ChromeLayoutProbe]::GetWindowThreadProcessId($p.MainWindowHandle,[ref]$owner);if($owner -ne $p.Id){throw 'Owned main window unavailable.'};$o.h=$p.MainWindowHandle;Cmd $o state;$o}
try{
 foreach($scale in 1.25,1.5,1.75,2.0){
  $round=[MidpointRounding]::AwayFromZero
  $font=[Drawing.Font]::new('Segoe UI',[float][Math]::Round(10*$scale,$round),[Drawing.FontStyle]::Regular,[Drawing.GraphicsUnit]::Pixel)
  try{$label=[Windows.Forms.TextRenderer]::MeasureText('Downloads',$font,[Drawing.Size]::Empty,[Windows.Forms.TextFormatFlags]::NoPadding).Width}finally{$font.Dispose()}
  $cell=[Math]::Floor(([Math]::Round(180*$scale,$round)-2*[Math]::Round(10*$scale,$round))/3)
  $checks.Add(@{name="simulated $([int]($scale*100))% scaling Downloads label measurement (recorded, NOT asserted; TextRenderer width is machine-dependent, fits=$($label -le $cell))";success=$true;value="measured label=$label scaled cell=$cell"})
 }
 # Downloads button (owner, 2026-12-10, replaces the WPF rule): absent without records and also for records from an earlier session (already seen).
 $seed=Join-Path $work 'seeded';[void][IO.Directory]::CreateDirectory($seed);[IO.File]::WriteAllText((Join-Path $seed 'native-downloads.v1'),"RaijinNativeDownloads=1`nd`t1`t0`t10`t10`thttps://example.invalid/a.bin`tC:\Raijin-owned\a.bin`n")
 $o=Start-Owned $false 'seeded';$s=State $o;$d=Rect $s.head.download
 Check 'normal horizontal toolbar hides Downloads for downloads from an earlier session' ($d[2] -le $d[0]) ($s.head|ConvertTo-Json -Compress)
 Cmd $o 'theme:Charge'
 Check-MaximizedCorner $o
 [ChromeLayoutProbe]::RefreshDpi($o.h);$before=[ChromeLayoutProbe]::GetGuiResources($o.p.Handle,0)
 foreach($i in 1..12){[ChromeLayoutProbe]::RefreshDpi($o.h)}
 $after=[ChromeLayoutProbe]::GetGuiResources($o.p.Handle,0)
 Check 'repeated DPI notifications release the old address and icon fonts' ($before -gt 0 -and $after -le $before+6) "GDI objects $before -> $after"
 foreach($private in @($false,$true)){
  $tag=if($private){'private'}else{'normal'};$o=Start-Owned $private;$dpi=[ChromeLayoutProbe]::GetDpiForWindow($o.h)/96.0
  Capture $o "$tag-single"
  foreach($i in 1..24){Cmd $o 'new-tab'}
  $s=State $o;$head=$s.head;$view=Rect $head.view;$caption=Rect $head.caption;$ar=Rect $head.left;$badge=Rect $head.badge;$last=Rect $s.tabs[-1].clip
  Check "$tag top tabs overflow and reveal the newest tab" ([int]$head.max -gt 0 -and [int]$head.offset -gt 0 -and $last[2] -gt $last[0]) ($head|ConvertTo-Json -Compress)
  Check "$tag tabs and scroll arrows stop before window captions" ($view[2] -lt $caption[0] -and $ar[0] -ge $badge[2]*[int]$private -and [ChromeLayoutProbe]::TabsInside($o.h,$view[0],$view[2])) 'actual native MSAA tab locations'
  Capture $o "$tag-overflow"
  Cmd $o 'select:0';$s=State $o;Check "$tag first-tab selection restores the start of the strip" ($s.head.offset -eq '0') ($s.head|ConvertTo-Json -Compress)
  $action=[ChromeLayoutProbe]::Action($o.h,'Scroll tabs right');Start-Sleep -Milliseconds 200;$s=State $o
  Check "$tag accessible right arrow scrolls by the WPF distance" ($action -and [int]$s.head.offset -eq [int](200*$dpi)) ($s.head|ConvertTo-Json -Compress)
  $view=Rect $s.head.view;$point=[ChromeLayoutProbe+P]::new();$point.X=[int](($view[0]+$view[2])/2);$point.Y=[int](20*$dpi);[void][ChromeLayoutProbe]::ClientToScreen($o.h,[ref]$point);[void][ChromeLayoutProbe]::PostMessageW($o.h,0x20A,[IntPtr]((-120 -band 65535) -shl 16),[IntPtr](($point.Y -shl 16) -bor ($point.X -band 65535)));Start-Sleep -Milliseconds 200;$s=State $o
  Check "$tag wheel scroll follows WPF horizontal scrolling" ([int]$s.head.offset -eq [int](320*$dpi)) ($s.head|ConvertTo-Json -Compress)
  Cmd $o 'select:0';$s=State $o;$r=Rect $s.head.right;[ChromeLayoutProbe]::Click($o.h,[int](($r[0]+$r[2])/2),[int](($r[1]+$r[3])/2));Start-Sleep -Milliseconds 200;$s=State $o
  Check "$tag the drawn arrow hit area scrolls the strip" ([int]$s.head.offset -eq [int](200*$dpi)) ($s.head|ConvertTo-Json -Compress)
  Cmd $o 'select:24';$before=(State $o).tabs.Count;$left=[ChromeLayoutProbe]::Action($o.h,'Scroll tabs left');Start-Sleep -Milliseconds 150;Cmd $o 'select:0';$s=State $o;$r=Rect $s.tabs[1].raw
  [ChromeLayoutProbe]::Middle($o.h,[int](($r[0]+$r[2])/2),[int](20*$dpi));Start-Sleep -Milliseconds 200;$s=State $o
  Check "$tag a middle click closes an inactive icon-only tab (squeezed tabs show no close button, as in Edge)" ($left -and $s.tabs.Count -eq $before-1) "before=$before after=$($s.tabs.Count)"
  $before=$s.tabs.Count;$r=Rect $s.tabs[0].raw;[ChromeLayoutProbe]::Click($o.h,[int](($r[0]+$r[2])/2),[int](20*$dpi));Start-Sleep -Milliseconds 200;$s=State $o
  Check "$tag the selected icon-only tab shows its close button and it closes the tab" ($s.tabs.Count -eq $before-1) "before=$before after=$($s.tabs.Count)"
  $outer=[ChromeLayoutProbe+R]::new();[void][ChromeLayoutProbe]::GetWindowRect($o.h,[ref]$outer);[void][ChromeLayoutProbe]::MoveWindow($o.h,$outer.L,$outer.T,[int](800*$dpi),[int](560*$dpi),$true);Cmd $o 'select:23';$s=State $o;$v=Rect $s.head.view;$cap=Rect $s.head.caption
  Check "$tag minimum WPF window size keeps tab controls separate" ($v[2] -lt $cap[0] -and [ChromeLayoutProbe]::TabsInside($o.h,$v[0],$v[2])) ($s.head|ConvertTo-Json -Compress)
  Capture $o "$tag-minimum"
  Cmd $o 'menu-command:32';Cmd $o 'slim-sidebar:0';Cmd $o 'sidebar-width:180';$s=State $o
  $address=Rect $s.head.address;$caption=Rect $s.head.caption;$footer=Rect $s.head.footer
  Check "$tag vertical toolbar stays below the caption row at minimum width" ($s.head.vertical -eq 'true' -and $address[1] -ge $caption[3] -and $address[2]-$address[0] -ge [int](300*$dpi)) ($s.head|ConvertTo-Json -Compress)
  $font=[Drawing.Font]::new('Segoe UI',[float][Math]::Round(10*$dpi,[MidpointRounding]::AwayFromZero),[Drawing.FontStyle]::Regular,[Drawing.GraphicsUnit]::Pixel)
  try{$label=[Windows.Forms.TextRenderer]::MeasureText('Downloads',$font,[Drawing.Size]::Empty,[Windows.Forms.TextFormatFlags]::NoPadding).Width}finally{$font.Dispose()}
  Check "$tag Downloads label and hit area fit the minimum sidebar" ($footer[2] -le [int](180*$dpi) -and $footer[2]-$footer[0] -ge $label) "label=$label cell=$($footer[2]-$footer[0]) dpi=$dpi"
  Check "$tag sidebar Downloads is exposed through its native accessibility action" ([ChromeLayoutProbe]::Action($o.h,'Downloads')) 'owned MSAA action'
  Cmd $o state
  Check "$tag the sidebar action opens Downloads" ((Get-Content (Join-Path $o.data native-downloads-state.txt) -Raw).StartsWith('panel=true')) 'owned panel'
  Capture $o "$tag-sidebar-minimum"
  Check "$tag the sidebar can be hidden from its toolbar control" ([ChromeLayoutProbe]::Action($o.h,'Show or hide the sidebar')) 'owned MSAA action'
  $s=State $o;$download=Rect $s.head.download;$toggle=Rect $s.head.toggle
  Check "$tag hiding the sidebar keeps restore in the toolbar and, like WPF, shows Downloads there only once a download exists" ($download[2] -le $download[0] -and $toggle[2] -gt $toggle[0] -and (Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw).Contains('sidebarVisible=false')) ($s.head|ConvertTo-Json -Compress)
  Check "$tag the toolbar control restores the sidebar" ([ChromeLayoutProbe]::Action($o.h,'Show or hide the sidebar')) 'owned MSAA action'
  Cmd $o state
  Check "$tag restoring the sidebar keeps its chosen width" ((Get-Content (Join-Path $o.data native-preferences-state.txt) -Raw) -match 'sidebarWidth=180;sidebarVisible=true') 'minimum width retained'
  Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running.ToArray())){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned normal/private lazy-home fixtures and directed native mouse/MSAA actions only. Real MSAA tab bounds, tab overflow/reveal, arrow and wheel scrolling, inactive close and 800x560-DIP window size. Captures require visual review. No global input, personal profile or release qualification.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
