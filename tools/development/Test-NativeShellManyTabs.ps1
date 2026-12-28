[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[int[]]$Steps=@(1,10,25,50,120),[int]$Rounds=4)
# Many tabs on an owned disposable profile with loopback pages only: 1 to 120 tabs with long, unbroken, right-to-left, emoji, combining and empty titles and no icons,
# in both tab layouts. Asserted: every tab opens, any tab can be reached, the shell stays responsive, closing them gives windows, GDI objects and handles back over
# repeated rounds, a restart brings all tabs back without starting a page process for each, and closing during loads is safe. Recorded: memory and counts per step.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;using System.Runtime.InteropServices;
public static class ManyTabs{
 static TcpListener l;static string[] titles;public static int Served;
 public static int Start(string[] t){titles=t;l=new TcpListener(IPAddress.Loopback,0);l.Start();var th=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});th.IsBackground=true;th.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=3000;var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h;while((h=r.ReadLine())!=null&&h.Length>0){}
  var p=line.Split(' ')[1].Trim('/');Interlocked.Increment(ref Served);if(p.StartsWith("slow"))Thread.Sleep(2500);int n;string st="200 OK",body="";if(int.TryParse(p.Split('?')[0].Replace("slow",""),out n))body="<!doctype html><meta charset=utf-8><title>"+titles[n%titles.Length]+"</title><h1>"+n+"</h1>";else st="404 Not Found";
  var b=Encoding.UTF8.GetBytes(body);var d=Encoding.ASCII.GetBytes("HTTP/1.1 "+st+"\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: "+b.Length+"\r\nConnection: close\r\n\r\n");s.Write(d,0,d.Length);s.Write(b,0,b.Length);}}catch{}}
 [DllImport("user32.dll")]public static extern uint GetGuiResources(IntPtr p,uint f);[DllImport("user32.dll")]public static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr w,IntPtr l,uint f,uint t,out IntPtr r);
 [DllImport("user32.dll")]static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);[StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);
 // Full-access process handles inside the shell. Raijin itself opens processes only with limited rights, but in a foreground window the WebView2 runtime (or a
 // system-wide injected module) leaves two to three full-access handles per page process it starts and never closes them: reproduced with Microsoft's own WebView2
 // WinForms control in a separate minimal host, so they are counted apart from the shell's own handles (docs/PRODUCTION-QUALITY-AUDIT-2026-12-20.md, A11).
 [DllImport("ntdll.dll")]static extern int NtQuerySystemInformation(int c,IntPtr b,int l,out int r);[DllImport("ntdll.dll")]static extern int NtQueryObject(IntPtr h,int c,IntPtr b,int l,out int r);
 [DllImport("kernel32.dll")]static extern IntPtr OpenProcess(int a,bool i,int p);[DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);[DllImport("kernel32.dll")]static extern IntPtr GetCurrentProcess();
 [DllImport("kernel32.dll")]static extern bool DuplicateHandle(IntPtr sp,IntPtr sh,IntPtr tp,out IntPtr th,int a,bool i,int o);
 public static int FullProcessHandles(int pid){int len=1<<24,r,st;IntPtr buf=Marshal.AllocHGlobal(len);try{while((st=NtQuerySystemInformation(64,buf,len,out r))==unchecked((int)0xC0000004)){Marshal.FreeHGlobal(buf);len=Math.Max(len*2,r+65536);buf=Marshal.AllocHGlobal(len);}if(st!=0)return -1;
  long n=Marshal.ReadIntPtr(buf).ToInt64();int sz=IntPtr.Size*3+16,count=0;IntPtr proc=OpenProcess(0x40,false,pid);if(proc==IntPtr.Zero)return -1;IntPtr tb=Marshal.AllocHGlobal(4096);
  try{for(long i=0;i<n;i++){IntPtr e=buf+IntPtr.Size*2+(int)(i*sz);if(Marshal.ReadIntPtr(e+IntPtr.Size).ToInt64()!=pid||Marshal.ReadInt32(e+IntPtr.Size*3)!=0x1FFFFF)continue;IntPtr d;
   if(DuplicateHandle(proc,Marshal.ReadIntPtr(e+IntPtr.Size*2),GetCurrentProcess(),out d,0,false,2)){int q;if(NtQueryObject(d,2,tb,4096,out q)==0&&Marshal.PtrToStringUni(Marshal.ReadIntPtr(tb+IntPtr.Size),Marshal.ReadInt16(tb)/2)=="Process")count++;CloseHandle(d);}}}
  finally{Marshal.FreeHGlobal(tb);CloseHandle(proc);}return count;}finally{Marshal.FreeHGlobal(buf);}}
 public static void Shot(IntPtr h,string f){R r;GetWindowRect(h,out r);using(var b=new System.Drawing.Bitmap(r.Rt-r.L,r.B-r.T)){using(var g=System.Drawing.Graphics.FromImage(b)){var dc=g.GetHdc();PrintWindow(h,dc,2);g.ReleaseHdc(dc);}b.Save(f);}}
}
'@ -ReferencedAssemblies System.Drawing
$u={param($a) -join ($a|%{[char]::ConvertFromUtf32($_)})}
$titles=@('Short','',('A title that goes on and on '*40),('Unbroken'*200),"$(& $u 0x05E9,0x05DC,0x05D5,0x05DD) $(& $u 0x0645,0x0631,0x062D,0x0628,0x0627) 123 (mixed)",(& $u 0x1F680,0x1F468,0x200D,0x1F469,0x200D,0x1F467,0x1F1EF,0x1F1F5,0x26A1),"e$(& $u 0x0301,0x0302,0x0303,0x0304,0x0305) zalgo",(& $u 0x65E5,0x672C,0x8A9E,0x306E,0x30DA,0x30FC,0x30B8),"$(& $u 0x202E)reversed by an override$(& $u 0x202C)",'&amp; &lt;b&gt; ampersand &amp;&amp; tab&#9;newline&#10;end')
$port=[ManyTabs]::Start($titles);$base="http://127.0.0.1:$port"
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/many-tabs-'+[guid]::NewGuid().ToString('N'))
$checks=[Collections.Generic.List[object]]::new();$series=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value="$v"})}
function Cmd($v,[int]$seconds=60){if($p.HasExited){throw "The browser exited (code $($p.ExitCode)) before: $v"};$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);$w=[Diagnostics.Stopwatch]::StartNew();while(Test-Path $f){if($w.Elapsed.TotalSeconds -gt $seconds){throw "Command not taken in $seconds s: $v"};Start-Sleep -Milliseconds 20};$w.ElapsedMilliseconds}
function State{[void](Cmd 'state');Start-Sleep -Milliseconds 150;@(Get-Content (Join-Path $data native-state.txt)|?{$_ -match '^tab='})}
function Until([scriptblock]$ok,[int]$seconds=60){$w=[Diagnostics.Stopwatch]::StartNew();while($w.Elapsed.TotalSeconds -lt $seconds){if(& $ok){return $true};Start-Sleep -Milliseconds 250};$false}
function Launch{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;$script:h=Wait-Window $p 40;if($h -eq [IntPtr]::Zero){throw 'No window'};[void](Until {Test-Path (Join-Path $data security-checks.txt)} 40)}
function Sample($label){$p.Refresh();$s=Get-TreeStats $p.Id;$r=[IntPtr]::Zero;$w=[Diagnostics.Stopwatch]::StartNew();[void][ManyTabs]::SendMessageTimeoutW($h,0,[IntPtr]::Zero,[IntPtr]::Zero,2,10000,[ref]$r)
 $o=[pscustomobject]@{step=$label;tabs=(State).Count;privateMB=$s.privateMB;processes=$s.processes;handles=$p.HandleCount;fullProcessHandles=[ManyTabs]::FullProcessHandles($p.Id);threads=$p.Threads.Count;gdi=[ManyTabs]::GetGuiResources($p.Handle,0);user=[ManyTabs]::GetGuiResources($p.Handle,1);shellMB=[math]::Round($p.PrivateMemorySize64/1MB,1);answerMs=$w.ElapsedMilliseconds};$series.Add($o);$o}
function Close-To($n){$c=(State).Count;if($c -gt $n){[void](Cmd ((($c-1)..$n|%{"close:$_"}) -join "`n"))}}
try{
 foreach($vertical in 'false','true'){
  $name=if($vertical -eq 'true'){'sidebar'}else{'top tabs'};$data=Join-Path $root $vertical;[void][IO.Directory]::CreateDirectory($data)
  [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=$vertical`n")
  Launch;[void](Cmd "navigate-active:$base/0")
  foreach($n in $Steps){
   $have=(State).Count;if($n -gt $have){[void](Cmd (($have..($n-1)|%{"page-new-tab:$base/$_"}) -join "`n"))}
   $ok=Until {(State).Count -eq $n} 60;$o=Sample "$name $n";Check "$name`: $n tabs open and the window answers" ($ok -and $o.answerMs -lt 2000) "tabs=$($o.tabs) answered in $($o.answerMs) ms"
   if($n -in 10,120){foreach($k in 0,[int]($n/2),($n-1)){[void](Cmd "select-tab:$k");Start-Sleep -Milliseconds 300;$s=State;Check "$name`: tab $($k+1) of $n can be reached" ($s[$k] -match 'active=true') $s[$k].Substring(0,[math]::Min(90,$s[$k].Length))};Start-Sleep -Milliseconds 500;[ManyTabs]::Shot($h,"$Output-$vertical-$n.png")}
  }
  # Fast switching through everything, then the same strip opened and closed again and again: what it took must come back.
  $max=$Steps[-1];$ms=Cmd ((0..($max-1)|%{"select-tab:$_"}) -join "`n") 120;Check "$name`: switching through all $max tabs at once stays alive" (!$p.HasExited) "$ms ms until taken"
  $rest=@();foreach($r in 1..$Rounds){Close-To 1;[void](Until {(State).Count -eq 1});Start-Sleep 4;$rest+=Sample "$name round $r closed";if($r -lt $Rounds){[void](Cmd ((1..39|%{"page-new-tab:$base/$_"}) -join "`n"));[void](Until {(State).Count -eq 40});Start-Sleep 2}}
  $a=$rest[1];$b=$rest[-1];Check "$name`: after the first round (one-time caches), opening and closing tabs again leaves no windows, drawing objects or handles behind (the runtime's full-access page-process handles counted apart)" ($a.fullProcessHandles -ge 0 -and $b.fullProcessHandles -ge 0 -and $b.gdi -le $a.gdi+12 -and $b.user -le $a.user+12 -and ($b.handles-$b.fullProcessHandles) -le ($a.handles-$a.fullProcessHandles)+120) "GDI $($a.gdi)->$($b.gdi) USER $($a.user)->$($b.user) handles $($a.handles)->$($b.handles), of them the runtime's full-access page-process handles $($a.fullProcessHandles)->$($b.fullProcessHandles) shell MB $($a.shellMB)->$($b.shellMB)"
  # Closing tabs while their pages are still being fetched.
  foreach($r in 1..5){[void](Cmd ((1..12|%{"page-new-tab:$base/slow$_"}) -join "`n"));Start-Sleep -Milliseconds (60*$r);Close-To 1};Start-Sleep 3;Check "$name`: closing tabs while they load is safe" (!$p.HasExited -and (State).Count -eq 1) ''
  # Restart with many tabs: all come back, and only what is shown gets a page process.
  [void](Cmd ((1..59|%{"page-new-tab:$base/$_"}) -join "`n"));[void](Until {(State).Count -eq 60});[void](Cmd 'select-tab:30');Start-Sleep 3;Stop-NativeFixture $p $data;Check "$name`: closes cleanly with 60 tabs" $p.HasExited ''
  Launch;$ok=Until {(State).Count -eq 60} 30;Start-Sleep 5;$o=Sample "$name restored";Check "$name`: a restart brings all 60 tabs back without a page process for each" ($ok -and $o.processes -lt 30) "tabs=$($o.tabs) processes=$($o.processes) private=$($o.privateMB) MB"
  Stop-NativeFixture $p $data
 }
}catch{$failure="$($_.Exception.Message) line $($_.InvocationInfo.ScriptLineNumber)"}finally{if($p -and !$p.HasExited){Stop-NativeFixture $p $data};[ManyTabs]::Stop()}
[ordered]@{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();series=$series.ToArray();scope='Owned disposable profiles and loopback pages only.'}|ConvertTo-Json -Depth 5|Set-Content $Output
$series|Format-Table -AutoSize|Out-String -Width 200;$checks|%{'{0,-5} {1}{2}' -f $(if($_.success){'PASS'}else{'FAIL'}),$_.name,$(if(!$_.success){" :: $($_.value)"})};if($failure){"FAILURE: $failure"};if($failure -or ($checks|?{!$_.success})){exit 1}
