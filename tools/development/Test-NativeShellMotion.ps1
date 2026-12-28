[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$FaultExe,[Parameter(Mandatory)][string]$Output)
# Motion (the animations WPF 0.9.29.2 had): the Welcome page transitions, dots, check pops, ring/tick, and the 140 ms entrance fades of popups and pages.
# Owned fixture profiles only. The Welcome window is observed with PrintWindow (own window, no global input) and BM_CLICK; "off" (what Windows' Show animations off
# gives) is observed as the test-channel default of the normal build. Motion on is forced with RAIJIN_TEST_MOTION (fault build) or the `motion:on` command.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text;
public static class MotionWin {
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
 struct RECT { public int L,T,R,B; }
 [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
 // Screen copy of the owned welcome window rectangle, only while no other process's window covers it (PrintWindow never returns for this window).
 [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p); [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f); struct POINT { public int X,Y; }
 [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint f);
 // The owned welcome window is put above other windows without taking focus, so a screen copy of its rectangle shows only itself.
 public static void Top(IntPtr h){ SetWindowPos(h,(IntPtr)(-1),0,0,0,0,0x13); }
 public static Bitmap Shot(IntPtr h){ RECT q; GetWindowRect(h,out q); uint own,pid; GetWindowThreadProcessId(h,out own); foreach(var pt in new[]{new POINT{X=q.L+60,Y=q.T+60},new POINT{X=(q.L+q.R)/2,Y=(q.T+q.B)/2},new POINT{X=q.R-60,Y=q.T+60},new POINT{X=q.L+60,Y=q.B-60},new POINT{X=q.R-60,Y=q.B-60}}){ GetWindowThreadProcessId(GetAncestor(WindowFromPoint(pt),2),out pid); if(pid!=own) throw new Exception("another window covers the welcome window; nothing was captured"); } RECT r; GetWindowRect(h,out r); var b=new Bitmap(r.R-r.L,r.B-r.T); using(var g=Graphics.FromImage(b)){ g.CopyFromScreen(r.L,r.T,0,0,b.Size);} return b; }
 // Fraction of pixels (in a band of rows) that differ noticeably between two shots.
 public static double Diff(Bitmap a, Bitmap b, int y0, int y1){ int w=Math.Min(a.Width,b.Width), n=0, t=0; for(int y=y0;y<Math.Min(y1,Math.Min(a.Height,b.Height));y+=2) for(int x=0;x<w;x+=2){ var p=a.GetPixel(x,y); var q=b.GetPixel(x,y); t++; if(Math.Abs(p.R-q.R)+Math.Abs(p.G-q.G)+Math.Abs(p.B-q.B)>24) n++; } return t==0?0:(double)n/t; }
 public static string Text(IntPtr h){ var sb=new StringBuilder(512); SendText(h,0x000D,(IntPtr)512,sb); return sb.ToString(); }
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
}
'@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-motion-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
function Launch($exe,$data,$motion){if($motion){$env:RAIJIN_TEST_MOTION='1'}else{Remove-Item Env:RAIJIN_TEST_MOTION -ErrorAction SilentlyContinue};[void][IO.Directory]::CreateDirectory($data)
 $p=Start-Process $exe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-welcome') -PassThru;Remove-Item Env:RAIJIN_TEST_MOTION -ErrorAction SilentlyContinue;$running.Add($p);@{p=$p;data=$data}}
function Welcome($o){for($i=0;$i -lt 120;$i++){$h=[MotionWin]::FindWindowW('RaijinWelcome','Welcome to Raijin');if($h -ne [IntPtr]::Zero){$id=0;[void][MotionWin]::GetWindowThreadProcessId($h,[ref]$id);if($id -eq $o.p.Id){[MotionWin]::Top($h);return $h}};Start-Sleep -Milliseconds 50};throw 'No welcome window'}
function Click($w,$id){[void][MotionWin]::SendMessageW([MotionWin]::GetDlgItem($w,$id),0x00F5,[IntPtr]::Zero,[IntPtr]::Zero)}
function Shown($w,$id){[MotionWin]::IsWindowVisible([MotionWin]::GetDlgItem($w,$id))}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 150}
function MotionState($o){Cmd $o 'motion-state';$m=@{};foreach($pair in ((Get-Content (Join-Path $o.data native-motion-state.txt)) -split ';')){$k,$v=$pair -split '=',2;$m[$k]=$v.Trim()};[pscustomobject]$m}
function Ready($o){for($i=0;$i -lt 120;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state';return}catch{}};throw 'Owned window not ready.'}
try{
 # --- Welcome with motion on (fault build) ---
 $o=Launch $FaultExe (Join-Path $work 'welcome-on') $true;$w=Welcome $o;$h=$null
 $early=[MotionWin]::Shot($w);Start-Sleep -Milliseconds 1600;$rest=[MotionWin]::Shot($w)
 $d=[MotionWin]::Diff($early,$rest,40,540)
 Check 'the first page animates in (an early frame differs from the settled page)' ($d -gt 0.01) "diff=$([math]::Round($d,3))"
 $settled1=$rest
 Click $w 11;Start-Sleep -Milliseconds 40
 $mid=[MotionWin]::Shot($w);$cardsMid=Shown $w 100;Start-Sleep -Milliseconds 1200;$cardsEnd=Shown $w 100;$end=[MotionWin]::Shot($w)
 Check 'a step change hides the page controls while it slides and fades in, then shows them' (!$cardsMid -and $cardsEnd) "mid=$cardsMid end=$cardsEnd"
 Check 'the mid-transition frame differs from the settled page' (([MotionWin]::Diff($mid,$end,40,540)) -gt 0.01) ([math]::Round([MotionWin]::Diff($mid,$end,40,540),3))
 Check 'footer (Back / Next) stays usable during the transition' ((Shown $w 10) -and (Shown $w 11)) ''
 # a chosen card's check pops (frame shortly after the click differs from the settled card)
 Click $w 102;Start-Sleep -Milliseconds 60;$popMid=[MotionWin]::Shot($w);Start-Sleep -Milliseconds 700;$popEnd=[MotionWin]::Shot($w)
 Check 'choosing a theme animates the check mark' (([MotionWin]::Diff($popMid,$popEnd,200,560)) -gt 0.0005) ([math]::Round([MotionWin]::Diff($popMid,$popEnd,200,560),4))
 Click $w 100
 # navigate to the last page: ring draws and the tick pops
 foreach($i in 1..5){Click $w 11;Start-Sleep -Milliseconds 700}
 Click $w 11;Start-Sleep -Milliseconds 1200
 # 0.9.5.1 and older re-showed earlier pages' cards when an entrance ended, stacking them over the last page
 $stale=@(100,101,110,111,120,121,130,133,140,141|?{Shown $w $_})
 Check 'earlier pages'' controls stay hidden after the transitions' ($stale.Count -eq 0) ($stale -join ',')
 $lastText=[MotionWin]::Text([MotionWin]::GetDlgItem($w,12))
 Check 'the last page shows Start browsing' ($lastText -eq 'Start browsing') $lastText
 Click $w 10;Start-Sleep -Milliseconds 900;Click $w 11;Start-Sleep -Milliseconds 80;$ringMid=[MotionWin]::Shot($w);Start-Sleep -Milliseconds 1500;$ringEnd=[MotionWin]::Shot($w)
 Check 'the final ring draws in and the tick pops (early frame differs from the settled one)' (([MotionWin]::Diff($ringMid,$ringEnd,40,200)) -gt 0.005) ([math]::Round([MotionWin]::Diff($ringMid,$ringEnd,40,200),4))
 # stepping again before an entrance ends must not bring back the previous page's controls (0.9.5.1 and older did)
 foreach($i in 1..4){Click $w 10;Start-Sleep -Milliseconds 120};Start-Sleep -Milliseconds 1200
 $stale=@(100,101,120,121,130,133,140,141|?{Shown $w $_})
 Check 'quick Back clicks show only the current page''s controls' ($stale.Count -eq 0 -and (Shown $w 110) -and (Shown $w 111)) "stale=$($stale -join ',') tabs=$(Shown $w 110)"
 foreach($i in 1..4){Click $w 11;Start-Sleep -Milliseconds 700};Start-Sleep -Milliseconds 600
 Click $w 12;Start-Sleep -Milliseconds 800
 Ready $o;Cmd $o 'motion:on'
 $before=MotionState $o
 Cmd $o "vsync-drop-next`nnew-tab"
 Start-Sleep -Milliseconds 500;$after=MotionState $o
 Check 'tab animation resumes after one failed frame post' ([int]$after.vsyncFrames -gt [int]$before.vsyncFrames) "vsync frames $($before.vsyncFrames) -> $($after.vsyncFrames)"
 Stop-NativeFixture $o.p $o.data
 # --- Welcome with motion off (normal build, test channel default = what Show animations off gives) ---
 $o=Launch $NativeExe (Join-Path $work 'welcome-off') $false;$w=Welcome $o
 Start-Sleep -Milliseconds 700;$a=[MotionWin]::Shot($w);Start-Sleep -Milliseconds 900;$b=[MotionWin]::Shot($w)
 Check 'with motion off the first page is already settled' (([MotionWin]::Diff($a,$b,40,540)) -lt 0.002) ([math]::Round([MotionWin]::Diff($a,$b,40,540),4))
 Click $w 11;Start-Sleep -Milliseconds 40;$cardsNow=Shown $w 100;$m1=[MotionWin]::Shot($w);Start-Sleep -Milliseconds 900;$m2=[MotionWin]::Shot($w)
 Check 'with motion off a step change shows the settled page at once' ($cardsNow -and ([MotionWin]::Diff($m1,$m2,40,540)) -lt 0.002) "visible=$cardsNow diff=$([math]::Round([MotionWin]::Diff($m1,$m2,40,540),4))"
 Click $w 12;Start-Sleep -Milliseconds 500;Click $w 13
 Stop-NativeFixture $o.p $o.data
 # --- Popup and page entrance fades (normal build, test channel) ---
 $o=Launch $NativeExe (Join-Path $work 'fades') $false;$w=Welcome $o;Click $w 13;Ready $o
 $s0=MotionState $o
 Check 'in the test channel motion is off by default' ($s0.enabled -eq 'False' -and [int]$s0.started -eq 0) "$($s0.enabled) started=$($s0.started)"
 Cmd $o 'motion:on';Cmd $o 'popup:shield';Start-Sleep -Milliseconds 400
 $s1=MotionState $o
 Check 'a toolbar popup fades in (one fade, several frames)' ($s1.enabled -eq 'True' -and [int]$s1.started -ge 1 -and [int]$s1.frames -ge 3) "started=$($s1.started) frames=$($s1.frames)"
 Cmd $o 'popup:close' ;Cmd $o 'settings';Start-Sleep -Milliseconds 400;Cmd $o 'new-tab';Start-Sleep -Milliseconds 400
 $s2=MotionState $o
 Check 'a page that becomes visible (home) fades in' ([int]$s2.started -gt [int]$s1.started) "started=$($s2.started)"
 $veil=[MotionWin]::FindWindowW('RaijinMotionVeil',$null)
 Check 'the fade layer is gone after the fade' ($veil -eq [IntPtr]::Zero) "$veil"
 Cmd $o 'popup:shield';Start-Sleep -Milliseconds 400
 $pop=[MotionWin]::FindWindowW('RaijinPopup',$null);$exOk=$true
 if($pop -ne [IntPtr]::Zero){ Add-Type -MemberDefinition '[DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")] public static extern IntPtr GetEx(IntPtr h,int i);' -Name MW -Namespace MotionNs -ErrorAction SilentlyContinue;$ex=[int64][MotionNs.MW]::GetEx($pop,-20);$exOk=(($ex -band 0x80000) -eq 0) }
 Check 'the popup is a normal window again once the fade ends (not left layered)' $exOk "ex=$ex"
 Stop-NativeFixture $o.p $o.data
}catch{$failure=$_.Exception.Message}finally{foreach($p in $running){if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}}
$result=[ordered]@{checks=$checks;failure=$failure;passed=($checks|?{$_.success}).Count;total=$checks.Count;exe=$NativeExe;faultExe=$FaultExe}
$result|ConvertTo-Json -Depth 6|Set-Content -LiteralPath $Output -Encoding UTF8
$checks|%{'{0,-5} {1}' -f $(if($_.success){'PASS'}else{'FAIL'}),$_.name};if($failure){"FAILURE: $failure";exit 1}
