param([Parameter(Mandatory)][string]$FaultExe,[Parameter(Mandatory)][string]$Output)
# Smoothness: how often each animation really moves, against the display's own rate. Owned fixture profiles, owned windows, posted messages only.
# The fault build writes every animation step and paint with its start and duration (RAIJIN_TEST_FRAME_LOG). Run it on an idle PC.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Drawing;using System.Drawing.Imaging;using System.Diagnostics;using System.Runtime.InteropServices;using System.Text;
public static class Smooth{
 [DllImport("dwmapi.dll")]static extern int DwmFlush();
 public static double Rate(){for(int i=0;i<10;i++)DwmFlush();var s=Stopwatch.StartNew();for(int i=0;i<120;i++)DwmFlush();return 120000.0/s.Elapsed.TotalMilliseconds;}
 delegate bool Enum(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);[DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);
 struct PT{public int X,Y;}[DllImport("user32.dll")]static extern bool ClientToScreen(IntPtr h,ref PT p);public static IntPtr At(IntPtr h,int x,int y){var p=new PT{X=x,Y=y};ClientToScreen(h,ref p);return (IntPtr)((p.Y<<16)|(p.X&0xFFFF));}
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);[DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 struct RC{public int L,T,R,B;}[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out RC r);[DllImport("user32.dll")]static extern bool RedrawWindow(IntPtr h,IntPtr r,IntPtr g,uint f);
 public static void Redraw(IntPtr h){RedrawWindow(h,IntPtr.Zero,IntPtr.Zero,0x0185);}
 // The screen inside the owned topmost window's page (its scroll bar left out: Windows fades it by itself).
 public static Bitmap Shot(IntPtr h){RC r;GetWindowRect(h,out r);var b=new Bitmap(r.R-r.L-40,r.B-r.T-4,PixelFormat.Format32bppRgb);using(var g=Graphics.FromImage(b))g.CopyFromScreen(r.L,r.T,0,0,b.Size);return b;}
 // A difference at most 3 pixels wide and 80 high is the blinking text cursor, not a drawing fault.
 public static int Differ(Bitmap a,Bitmap b){var ra=new Rectangle(0,0,a.Width,a.Height);var x=a.LockBits(ra,ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var y=b.LockBits(ra,ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var p=new int[a.Width*a.Height];var q=new int[p.Length];Marshal.Copy(x.Scan0,p,0,p.Length);Marshal.Copy(y.Scan0,q,0,q.Length);a.UnlockBits(x);b.UnlockBits(y);int n=0,l=99999,rr=-1,tt=99999,bb=-1;for(int i=0;i<p.Length;i++)if(((p[i]^q[i])&0xFFFFFF)!=0){n++;int cx=i%a.Width,cy=i/a.Width;l=Math.Min(l,cx);rr=Math.Max(rr,cx);tt=Math.Min(tt,cy);bb=Math.Max(bb,cy);}return n>0&&rr-l<3&&bb-tt<80?0:n;}
 static bool Is(IntPtr h,string c){var b=new StringBuilder(128);GetClassNameW(h,b,128);return b.ToString()==c;}
 public static IntPtr Top(int pid,string c){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&Is(h,c)){f=h;return false;}return true;},IntPtr.Zero);return f;}
 public static IntPtr Child(IntPtr r,string c){IntPtr f=IntPtr.Zero;EnumChildWindows(r,(h,l)=>{if(Is(h,c)&&IsWindowVisible(h)){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$rows=[Collections.Generic.List[object]]::new();$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"})}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/smooth-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data);$log=Join-Path $work frames.csv
function Cmd($v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 200 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50};if(Test-Path $f){throw "Command not taken: $v"}}
function Lines{if(!(Test-Path $log)){return @()};$s=[IO.FileStream]::new($log,'Open','Read','ReadWrite');try{@([IO.StreamReader]::new($s).ReadToEnd() -split "`r?`n"|?{$_})}finally{$s.Dispose()}}
function Wait($what,[scriptblock]$ok,$seconds=30){$w=[Diagnostics.Stopwatch]::StartNew();while($w.Elapsed.TotalSeconds -lt $seconds){$r=& $ok;if($r){return $r};Start-Sleep -Milliseconds 50};throw "Timed out: $what"}
# Waits until no step or paint was written for 250 ms.
function Quiet{$n=-1;$same=0;while($same -lt 5){$now=if(Test-Path $log){$s=[IO.FileStream]::new($log,'Open','Read','ReadWrite');$now=$s.Length;$s.Dispose()}else{0};$now=@($now)[-1];if($now -eq $n){$same++}else{$same=0;$n=$now};Start-Sleep -Milliseconds 50}}
# Runs one action and reports the frames of `$kind it caused: gaps inside an animation (over 100 ms is a pause between two), and their cost.
function Phase($name,$kind,[scriptblock]$do){
 Quiet;$from=@(Lines).Count;& $do;Quiet
 $f=@(@(Lines)|Select-Object -Skip $from|%{$c=$_ -split ',';if($c[0] -eq $kind){[pscustomobject]@{at=[double]$c[1];ms=[double]$c[2]/1000}}})
 $gaps=@(for($i=1;$i -lt $f.Count;$i++){$g=($f[$i].at-$f[$i-1].at)/1000;if($g -lt 100){$g}})
 if($gaps.Count -lt 5){$rows.Add([pscustomobject]@{name=$name;frames=$f.Count;rate=0;median=0;p95=0;worst=0;cost=0;costP95=0});return}
 $g=@($gaps|Sort-Object);$c=@($f.ms|Sort-Object);$at={param($a,$q)[math]::Round($a[[math]::Min($a.Count-1,[int]($a.Count*$q))],2)}
 $rows.Add([pscustomobject]@{name=$name;frames=$f.Count;rate=[math]::Round(1000/($gaps|Measure-Object -Average).Average,1);median=&$at $g 0.5;p95=&$at $g 0.95;worst=&$at $g 1;cost=&$at $c 0.5;costP95=&$at $c 0.95})
}
# Scrolling reuses finished pixels: what is on screen after it must be exactly what a full redraw gives, at several places of the page.
function Same($name,$h){$worst=0;$moved=0;$i=0;$first=[Smooth]::Shot($h);foreach($d in -120,-240,-120,240,-360){$i++;[void][Smooth]::PostMessageW($h,0x020A,[IntPtr]($d*65536),[IntPtr]::Zero);Quiet
  $a=[Smooth]::Shot($h);$moved=[math]::Max($moved,[Smooth]::Differ($first,$a));[Smooth]::Redraw($h);Cmd 'state';Quiet;$b=[Smooth]::Shot($h);$n=[Smooth]::Differ($a,$b);if($n -gt $worst){$worst=$n;$a.Save("$Output-$name-$i-scrolled.png");$b.Save("$Output-$name-$i-redrawn.png")}}
 Check "$name`: the scrolled page is exactly the redrawn page" ($worst -eq 0 -and $moved -gt 0) "different pixels=$worst moved=$moved"}
try{
 $hz=[Smooth]::Rate()
 $env:RAIJIN_TEST_MOTION='1';$env:RAIJIN_TEST_FRAME_LOG=$log
 $p=Start-Process $FaultExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-welcome') -PassThru
 Remove-Item Env:RAIJIN_TEST_MOTION,Env:RAIJIN_TEST_FRAME_LOG
 $w=Wait 'Welcome' {$h=[Smooth]::Top($p.Id,'RaijinWelcome');if($h -ne [IntPtr]::Zero){$h}}
 [void][Smooth]::SetWindowPos($w,[IntPtr](-1),0,0,0,0,0x13)
 Phase 'Welcome: next page' 'paint-welcome' {[void][Smooth]::PostMessageW([Smooth]::GetDlgItem($w,11),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero)}
 [void][Smooth]::PostMessageW([Smooth]::GetDlgItem($w,13),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero)
 $main=Wait 'browser window' {$h=[Smooth]::Top($p.Id,'RaijinNativeShell');if($h -ne [IntPtr]::Zero -and [Smooth]::IsWindowVisible($h)){$h}}
 [void][Smooth]::SetWindowPos($main,[IntPtr](-1),0,0,0,0,0x13);Cmd 'state';Cmd 'motion:on'
 Phase 'Tabs: open a tab' 'paint-main' {foreach($i in 1..6){Cmd 'new-tab';Quiet}}
 Phase 'Popup: fade in' 'step' {foreach($i in 1..4){Cmd 'popup:shield';Quiet;Cmd 'popup:close'}}
 Cmd 'new-tab'; foreach($i in 1..4){Cmd (("new-tab`n"*6).Trim())}
 Phase 'Sidebar: wheel' 'paint-main' {foreach($d in 120,120,120,-120,-120,-120){[void][Smooth]::PostMessageW($main,0x020A,[IntPtr]($d*65536),([Smooth]::At($main,20,300)));Quiet}}
 [void][Smooth]::SetWindowPos($main,[IntPtr](-1),40,40,1280,640,0x10) # low enough that the page scrolls
 Cmd 'settings';$vp=Wait 'Settings' {$h=[Smooth]::Child($main,'RaijinNativePageViewport');if($h -ne [IntPtr]::Zero -and [Smooth]::IsWindowVisible($h)){$h}}
 Phase 'Settings: single notches' 'scroll-page' {foreach($d in -120,-120,-120,120,120,120){[void][Smooth]::PostMessageW($vp,0x020A,[IntPtr]($d*65536),[IntPtr]::Zero);Quiet}}
 Phase 'Settings: fast wheel' 'scroll-page' {foreach($i in 1..24){$d=if($i -le 12){-120}else{120};[void][Smooth]::PostMessageW($vp,0x020A,[IntPtr]($d*65536),[IntPtr]::Zero);Start-Sleep -Milliseconds 40}}
 # Settings redraws many real Windows controls per step, so it is held to 60 steps a second (it was 41, jumping a whole notch at a time).
 Same 'Settings' $vp
 Cmd 'ext-dialog';$ext=Wait 'Extensions' {$h=[Smooth]::Child($main,'#32770');if($h -ne [IntPtr]::Zero -and [Smooth]::IsWindowVisible($h)){$h}}
 Cmd 'test-dpi:192';[void][Smooth]::SetWindowPos($main,[IntPtr](-1),40,40,1600,800,0x10);Cmd 'state' # larger scale: the page overflows even without extensions
 Check 'the Extensions page overflows in this test' ((Get-Content (Join-Path $data native-extension-page-state.txt) -Raw) -match 'content=(\d+)' -and [int]$matches[1] -gt 700) $matches[0]
 Phase 'Extensions: single notches' 'scroll-ext' {foreach($d in -120,-120,-120,120,120,120){[void][Smooth]::PostMessageW($ext,0x020A,[IntPtr]($d*65536),[IntPtr]::Zero);Quiet}}
 Same 'Extensions' $ext
 foreach($r in $rows){$page=$r.name -match '^(Settings|Extensions)';Check "$($r.name) moves $(if($page){'at 60 steps a second or more'}else{"at the display's rate"})" $(if($page){$r.frames -ge 30 -and $r.cost -le 16.7}else{$r.rate -ge $hz*0.85}) "rate=$($r.rate) of $([math]::Round($hz,1)) frames=$($r.frames) gap=$($r.median)/$($r.p95)/$($r.worst) ms cost=$($r.cost)/$($r.costP95) ms"}
}catch{$failure="$($_.Exception.Message) line $($_.InvocationInfo.ScriptLineNumber)"}finally{if($p -and !$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
[ordered]@{checks=$checks;failure=$failure;displayRate=$hz;rows=$rows;passed=@($checks|?{$_.success}).Count;total=$checks.Count;exe=$FaultExe;log=$log}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output -Encoding UTF8
"display $([math]::Round($hz,1)) Hz";$rows|Format-Table -AutoSize|Out-String -Width 160;$checks|?{$_.name -like "*redrawn page"}|%{"$($_.success) $($_.name) :: $($_.value)"};$checks|?{!$_.success}|%{"FAIL $($_.name) :: $($_.value)"};if($failure){"FAILURE: $failure";exit 1}
