[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int]$Rounds=4)
# White flashes in dark mode: website dark mode on, light loopback pages, owned disposable profile. The page area of the owned window is read
# from the screen as fast as Windows composes it during a cold start with restored tabs, navigation, a new tab, tab switches, back and reload.
# A flash is a frame whose page area is mostly light. The owned window is kept on top without being activated; no input is sent.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;using System.Text;using System.Threading;
public static class FlashEye{
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}[StructLayout(LayoutKind.Sequential)]public struct PT{public int X,Y;}
 [StructLayout(LayoutKind.Sequential)]struct BI{public int size,w,h;public short planes,bits;public int comp,img,xp,yp,used,imp,c0;}
 delegate bool E(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(E e,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")]static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(PT p);[DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint f);
 [DllImport("user32.dll")]static extern IntPtr GetDC(IntPtr h);[DllImport("user32.dll")]static extern int ReleaseDC(IntPtr h,IntPtr d);
 [DllImport("gdi32.dll")]static extern IntPtr CreateCompatibleDC(IntPtr d);[DllImport("gdi32.dll")]static extern bool DeleteDC(IntPtr d);
 [DllImport("gdi32.dll")]static extern IntPtr CreateDIBSection(IntPtr d,ref BI b,uint u,out IntPtr bits,IntPtr s,uint o);
 [DllImport("gdi32.dll")]static extern IntPtr SelectObject(IntPtr d,IntPtr o);[DllImport("gdi32.dll")]static extern bool DeleteObject(IntPtr o);
 [DllImport("gdi32.dll")]static extern bool StretchBlt(IntPtr d,int x,int y,int w,int h,IntPtr s,int sx,int sy,int sw,int sh,uint rop);
 [DllImport("gdi32.dll")]static extern int SetStretchBltMode(IntPtr d,int m);
 [DllImport("dwmapi.dll")]static extern int DwmFlush();
 public class Frame{public double ms;public int light;public bool covered;public int luma;}
 static volatile bool stop;static Thread th;static List<Frame> log;static Stopwatch clock;static int pid;static IntPtr win;
 static IntPtr Find(){IntPtr best=IntPtr.Zero;long area=0;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)){RECT r;GetWindowRect(h,out r);long a=(long)(r.R-r.L)*(r.B-r.T);if(a>area&&r.R-r.L>400&&r.B-r.T>300){area=a;best=h;}}return true;},IntPtr.Zero);return best;}
 public static void Start(int process){pid=process;win=IntPtr.Zero;stop=false;log=new List<Frame>();clock=Stopwatch.StartNew();th=new Thread(Run);th.IsBackground=true;th.Priority=ThreadPriority.AboveNormal;th.Start();}
 public static Frame[] Stop(){stop=true;th.Join();return log.ToArray();}
 public static double Now(){return clock.Elapsed.TotalMilliseconds;}
 static void Run(){const int W=48,H=32;var bi=new BI{size=40,w=W,h=-H,planes=1,bits=32};IntPtr bits;var sc=GetDC(IntPtr.Zero);var dc=CreateCompatibleDC(sc);var bmp=CreateDIBSection(dc,ref bi,0,out bits,IntPtr.Zero,0);var old=SelectObject(dc,bmp);var px=new int[W*H];SetStretchBltMode(dc,3);
  while(!stop){if(win==IntPtr.Zero){win=Find();if(win==IntPtr.Zero){Thread.Sleep(2);continue;}SetWindowPos(win,new IntPtr(-1),0,0,0,0,0x13);}
   RECT r;if(!GetWindowRect(win,out r)){win=IntPtr.Zero;continue;}int w=r.R-r.L,h=r.B-r.T;int x=r.L+w*15/100,y=r.T+h*30/100,cw=w*70/100,ch=h*60/100;
   StretchBlt(dc,0,0,W,H,sc,x,y,cw,ch,0x00CC0020);double t=clock.Elapsed.TotalMilliseconds;Marshal.Copy(bits,px,0,px.Length);int n=0;long sum=0;foreach(int c in px){int l=(((c>>16)&255)*3+((c>>8)&255)*6+(c&255))/10;sum+=l;if(l>150)n++;}
   var top=GetAncestor(WindowFromPoint(new PT{X=x+cw/2,Y=y+ch/2}),2);uint op;GetWindowThreadProcessId(top,out op);
   log.Add(new Frame{ms=t,light=100*n/px.Length,luma=(int)(sum/px.Length),covered=op!=pid});DwmFlush();}
  SelectObject(dc,old);DeleteObject(bmp);DeleteDC(dc);ReleaseDC(IntPtr.Zero,sc);}
}
'@
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-dark-flash-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data)
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
$server=Start-Job -ArgumentList $port,$work -ScriptBlock {param($port,$work)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 $text='<p>Ordinary light page with black text for reading.</p>'*60
 while($true){$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$q=$r.ReadLine();if(!$q){continue};while($r.ReadLine()){};$path=($q -split ' ')[1]
  $style=if($path -like '/plain*'){''}else{'<style>body{background:#fff;color:#000}</style>'}
  $b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>$($path.Trim('/'))</title>$style<body>$text</body>");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: $($b.Length)`r`nContent-Type: text/html`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}
[IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=9`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=Dark`ndarkFrom=20:00`nlightFrom=07:00`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=true`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`n",[Text.UTF8Encoding]::new($false))
$control=$null;$rows=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Launch{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;[FlashEye]::Start($script:p.Id)}
function Step($name,[scriptblock]$act,$ms=1300){[FlashEye]::Start($script:p.Id);Start-Sleep -Milliseconds 60;& $act;Start-Sleep -Milliseconds $ms;Note $name ([FlashEye]::Stop())}
function Note($name,$frames){$seen=@($frames|?{!$_.covered});$flash=@($seen|?{$_.light -ge 50});$at=if($flash.Count){"$([int]$flash[0].ms)-$([int]$flash[-1].ms) ms"}else{''}
 $rows.Add([pscustomobject]@{step=$name;frames=$seen.Count;covered=$frames.Count-$seen.Count;flashFrames=$flash.Count;at=$at;maxLight=($seen|Measure-Object light -Maximum).Maximum;endLuma=$(if($seen.Count){$seen[-1].luma}else{-1})})}
function Send($t){Send-NativeCommand $script:p $data $t}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 Launch;[void](Wait-Window $p 30);Start-Sleep 3;Note 'first start (new tab page)' ([FlashEye]::Stop())
 Step 'open a light page' {Send "navigate-active:$base/one"} 2500
 Step 'open an unstyled page in a new tab' {Send "new-tab`nnavigate-active:$base/plain"} 2500
 Step 'open a third page in a new tab' {Send "new-tab`nnavigate-active:$base/three"} 2500
 for($k=1;$k -le $Rounds;$k++){
  Step "switch tab $k" {Send "select:$($k%3)"} 500
  Step "navigate $k" {Send "navigate-active:$base/n$k"} 1200
  Step "navigate unstyled $k" {Send "navigate-active:$base/plain$k"} 1200
  Step "new tab page $k" {Send 'new-tab'} 900
  Step "close tab $k" {Send 'close:3'} 600}
 Start-Sleep 11;Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)
 for($k=1;$k -le 3;$k++){Start-Sleep 1;Launch;[void](Wait-Window $p 30);Start-Sleep 3;Note "cold start with restored tabs $k" ([FlashEye]::Stop())
  Step "first look at a restored tab $k" {Send 'select:0'} 1800
  Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)}
 # The meter itself: with website dark mode off, the same pages must read as light.
 $pf=Join-Path $data native-preferences.v1;[IO.File]::WriteAllText($pf,([IO.File]::ReadAllText($pf) -replace 'websiteMode=\w+','websiteMode=Light'))
 Launch;[void](Wait-Window $p 30);Start-Sleep 2;[void][FlashEye]::Stop();$n=$rows.Count;Step 'control' {Send "navigate-active:$base/control"} 1500;$control=$rows[$n];$rows.RemoveAt($n)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data};$server|Stop-Job;$server|Remove-Job -Force
 $bad=@($rows|?{$_.flashFrames -gt 0});$covered=@($rows|?{$_.frames -lt 10});$bright=@($rows|?{$_.endLuma -gt 110})
 $checks=@(@{name='the meter sees a light page when dark mode is off';success=$control.flashFrames -gt 20;value="$($control.flashFrames) light frames"},@{name='every step was seen on screen, uncovered';success=$rows.Count -gt 0 -and $covered.Count -eq 0;value=($covered.step -join ', ')},@{name='every step ends dark';success=$bright.Count -eq 0;value=($bright.step -join ', ')},@{name='no step shows a mostly light page area';success=$bad.Count -eq 0;value=(($bad|%{"$($_.step): $($_.flashFrames) frames at $($_.at)"}) -join '; ')})
 if(!$failure -and @($checks|?{!$_.success}).Count){$failure='check failed'}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks;steps=$rows.ToArray();scope='Owned profile, loopback pages, one monitor at its own refresh rate.'}|ConvertTo-Json -Depth 5|Set-Content $Output}
$rows|Format-Table -Auto|Out-String -Width 160
if($failure){throw $failure}
