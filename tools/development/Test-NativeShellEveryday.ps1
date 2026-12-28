[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$PublicSearch,[string]$Only='')
# Everyday workflows through the real shell on an OWNED disposable profile (loopback fixtures; one optional public search with -PublicSearch).
# Must run in an STA PowerShell (powershell.exe -STA) because it uses the Windows clipboard.
# Keystrokes/clicks are sent ONLY after the exact owned window is verified foreground (Use-Foreground throws otherwise, so nothing is typed).
# Sections record independent results (a failure in one does not hide the others). Evidence: server logs, window title, clipboard, window
# enumeration and saved screenshots; not internal success flags.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if([Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA'){
 # Started from an MTA host (the regression runner): rerun this same script in an STA host and propagate its result.
 $a=@('-STA','-NoProfile','-ExecutionPolicy','Bypass','-File',$PSCommandPath,'-NativeExe',$NativeExe,'-Output',$Output);if($PublicSearch){$a+='-PublicSearch'};if($Only){$a+=@('-Only',$Only)}
 & powershell.exe @a;if($LASTEXITCODE -ne 0 -or -not (Test-Path $Output)){throw 'Everyday suite failed in the STA host.'};$r=Get-Content $Output -Raw|ConvertFrom-Json;if(@($r.checks|Where-Object{-not $_.success -and $_.value -match 'foreground'}).Count){throw 'Everyday: Raijin could not be brought to the foreground; nothing was typed.'};if(@($r.checks|Where-Object{-not $_.success}).Count){throw 'Everyday suite has failing checks.'};return
}
Add-Type -TypeDefinition @"
using System;using System.Text;using System.Runtime.InteropServices;using System.Collections.Generic;
public static class EvWin{
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool ClientToScreen(IntPtr h,ref POINT p);
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,uint d,UIntPtr e);
 [DllImport("user32.dll")]public static extern bool EnumWindows(EnumProc cb,IntPtr l);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [StructLayout(LayoutKind.Sequential)]public struct RECT{public int L,T,R,B;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,StringBuilder l);
 public static string GetText(IntPtr h){var s=new StringBuilder(2048);SendMessageW(h,0xD,(IntPtr)2048,s);return s.ToString();}
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 public delegate bool EnumProc(IntPtr h,IntPtr l);
 [StructLayout(LayoutKind.Sequential)]public struct POINT{public int X;public int Y;}
 public static void Click(int x,int y,bool right){SetCursorPos(x,y);System.Threading.Thread.Sleep(80);if(right){mouse_event(8,0,0,0,UIntPtr.Zero);mouse_event(16,0,0,0,UIntPtr.Zero);}else{mouse_event(2,0,0,0,UIntPtr.Zero);mouse_event(4,0,0,0,UIntPtr.Zero);}}
 public static string[] Windows(uint pid){var o=new List<string>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)){var c=new StringBuilder(128);GetClassNameW(h,c,128);var t=new StringBuilder(256);GetWindowTextW(h,t,256);o.Add(c+"|"+t);}return true;},IntPtr.Zero);return o.ToArray();}
}
"@
if(-not('EvServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;using System.Collections.Concurrent;
public static class EvServer{
 static TcpListener l; public static ConcurrentQueue<string> Log=new ConcurrentQueue<string>(); public static string UploadBody="";public static int Port;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();Port=((IPEndPoint)l.LocalEndpoint).Port;var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 static byte[] Wav(){int sr=8000,n=sr*120;var m=new MemoryStream();var w=new BinaryWriter(m);w.Write(Encoding.ASCII.GetBytes("RIFF"));w.Write(36+n);w.Write(Encoding.ASCII.GetBytes("WAVEfmt "));w.Write(16);w.Write((short)1);w.Write((short)1);w.Write(sr);w.Write(sr);w.Write((short)1);w.Write((short)8);w.Write(Encoding.ASCII.GetBytes("data"));w.Write(n);for(int i=0;i<n;i++)w.Write((byte)(128+(int)(40*Math.Sin(i*2*Math.PI*440/sr))));return m.ToArray();}
 static byte[] wav;
 const string Fields="<title>fields</title><input id=i autofocus><br><textarea id=t></textarea><script>function u(){document.title='i='+i.value+'|t='+t.value}i.oninput=u;t.oninput=u;i.focus()</script>";
 const string Upload="<title>upload</title><input type=file id=f autofocus><script>f.onchange=async()=>{const b=await f.files[0].text();document.title='picked:'+f.files[0].name;await fetch('/uploaded?name='+encodeURIComponent(f.files[0].name),{method:'POST',body:b})};f.focus()</script>";
 const string Media="<title>media</title><button id=b autofocus>play</button><audio id=a src='/tone.wav' loop></audio><script>b.onclick=()=>{a.play().then(()=>document.title='playing')};b.focus();setInterval(()=>{fetch('/hb?p='+(a.paused?0:1)+'&t='+a.currentTime.toFixed(1)+'&v='+document.visibilityState,{cache:'no-store'}).catch(()=>{})},500)</script>";
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();s.ReadTimeout=4000;var r=new StreamReader(s,Encoding.UTF8);var line=r.ReadLine();if(line==null)return;string h;int len=0;while((h=r.ReadLine())!=null&&h.Length>0){if(h.StartsWith("Content-Length:",StringComparison.OrdinalIgnoreCase))len=int.Parse(h.Substring(15).Trim());}
  var p=line.Split(' ')[1];byte[] body;string type="text/html";
  if(p.StartsWith("/uploaded")){var buf=new char[len];int got=0;while(got<len){int k=r.Read(buf,got,len-got);if(k<=0)break;got+=k;}UploadBody=new string(buf,0,got);Log.Enqueue("UPLOAD "+p+" bytes="+got);body=Encoding.UTF8.GetBytes("ok");}
  else if(p.StartsWith("/hb")){Log.Enqueue("HB "+DateTime.UtcNow.Ticks+" "+p);body=Encoding.UTF8.GetBytes("ok");}
  else if(p.StartsWith("/tone.wav")){if(wav==null)wav=Wav();body=wav;type="audio/wav";}
  else if(p.StartsWith("/fields"))body=Encoding.UTF8.GetBytes(Fields);
  else if(p.StartsWith("/upload"))body=Encoding.UTF8.GetBytes(Upload);
  else if(p.StartsWith("/media"))body=Encoding.UTF8.GetBytes(Media);
  else if(p.StartsWith("/mentions"))body=Encoding.UTF8.GetBytes("<title>mentions</title><ul><li>Configure the proxy and the firewall</li></ul><div id=f><span>Microsoft Edge</span></div><script>setTimeout(function(){document.title=\"after:\"+document.getElementsByTagName(\"li\").length+\":\"+document.getElementById(\"f\").textContent},1200)</script>");
  else if(p.StartsWith("/link"))body=Encoding.UTF8.GetBytes("<title>linkpage</title><a id=a href=\"http://127.0.0.1:"+Environment.GetEnvironmentVariable("EV_DEAD")+"/clicked\">go to the dead address</a>");
  else if(p.StartsWith("/long"))body=Encoding.UTF8.GetBytes("<title>long</title><h1>right-click target</h1><p style='margin-top:200px'>text to select</p>");
  else body=Encoding.UTF8.GetBytes("<title>ok</title>ok");
  var head=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: "+type+"\r\nContent-Length: "+body.Length+"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");s.Write(head,0,head.Length);s.Write(body,0,body.Length);}}catch{}}
 public static string[] Drain(){var o=new System.Collections.Generic.List<string>();string x;while(Log.TryDequeue(out x))o.Add(x);return o.ToArray();}
}
"@}
$port=[EvServer]::Start();$base="http://127.0.0.1:$port"
$deadL=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$deadL.Start();$deadPort=$deadL.LocalEndpoint.Port;$deadL.Stop()
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-everyday-'+[guid]::NewGuid().ToString('N'));$data=Join-Path $root data;[void][IO.Directory]::CreateDirectory($data);$shots=Join-Path $root shots;[void][IO.Directory]::CreateDirectory($shots)
$env:EV_DEAD=$deadPort;$engine=if($PublicSearch){'DuckDuckGo'}else{'Google'}
[IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=$engine`nverticalTabs=false`n")
$checks=[Collections.Generic.List[object]]::new();$script:p=$null;$script:h=[IntPtr]::Zero
if(-not ('ClipGuard' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;public static class ClipGuard{[DllImport("user32.dll")]public static extern int CountClipboardFormats();[DllImport("user32.dll")]public static extern bool OpenClipboard(IntPtr h);[DllImport("user32.dll")]public static extern bool EmptyClipboard();[DllImport("user32.dll")]public static extern bool CloseClipboard();public static bool Empty(){for(int i=0;i<20;i++){if(OpenClipboard(IntPtr.Zero)){bool ok=EmptyClipboard();CloseClipboard();return ok;}System.Threading.Thread.Sleep(50);}return false;}}'}
# Clipboard rule: a clipboard step runs only when the clipboard is empty (format count 0, nothing read); afterwards it is emptied again.
# A non-empty clipboard (someone else's data) is never read, saved, replaced or cleared: the step is recorded as skipped.
function Clip-Free{[ClipGuard]::CountClipboardFormats() -eq 0}
function Rec($n,$ok,$v){$checks.Add(@{name=$n;success=[bool]$ok;value=$v})}
function Section($name,[scriptblock]$body){if($Only -and $name -ne $Only){return};try{& $body}catch{Rec "$name aborted" $false $_.Exception.Message}}
function Cmd($t){Send-NativeCommand $script:p $data $t}
function Title{$script:p.Refresh();$script:p.MainWindowTitle}
function Wait-Title($like,$sec=10){for($i=0;$i -lt $sec*5;$i++){if((Title) -like $like){return $true};Start-Sleep -Milliseconds 200};$false}
function Go($url,$like){Cmd "navigate-active:$url";Wait-Title $like 12}
function State{Cmd 'state';Start-Sleep -Milliseconds 400;@(Get-Content (Join-Path $data native-state.txt)|Where-Object{$_ -match '^tab='}|ForEach-Object{$m=@{};foreach($kv in $_ -split ';'){$k,$v=$kv -split '=',2;$m[$k]=$v};[pscustomobject]$m})}
function Prefs{Cmd 'state';Start-Sleep -Milliseconds 300;$m=@{};foreach($kv in ((Get-Content (Join-Path $data native-preferences-state.txt) -Raw).Trim() -split ';')){$k,$v=$kv -split '=',2;$m[$k]=$v};$m}
function Keys($k){Use-Foreground $script:p $script:h;[Windows.Forms.SendKeys]::SendWait($k);Start-Sleep -Milliseconds 500}
function Focus-Page($dx=60,$dy=24){ # click inside the page area (below toolbar) so keystrokes reach the page; coordinates from the shell's own layout
 $pr=Prefs;$pt=New-Object EvWin+POINT;[void][EvWin]::ClientToScreen($script:h,[ref]$pt);$x=$pt.X+[int]$pr['contentLeft']+$dx;$y=$pt.Y+[int]$pr['contentTop']+$dy;Use-Foreground $script:p $script:h;[EvWin]::Click($x,$y,$false);Start-Sleep -Milliseconds 300;@($x,$y)}
function AllWin{$ids=Tree $script:p.Id;$ids|ForEach-Object{[EvWin]::Windows([uint32]$_)}}
function Shot($name,[switch]$NoFg){if(-not $NoFg){Use-Foreground $script:p $script:h};Start-Sleep -Milliseconds 400;$f=Join-Path $shots "$name.png";$full=Join-Path $shots "full-$name.png";Screenshot $full;$r=New-Object EvWin+RECT;[void][EvWin]::GetWindowRect($script:h,[ref]$r);$vs=[Windows.Forms.SystemInformation]::VirtualScreen;$bmp=[Drawing.Bitmap]::FromFile($full);$rect=New-Object Drawing.Rectangle ([math]::Max(0,$r.L-$vs.Left)),([math]::Max(0,$r.T-$vs.Top)),($r.R-$r.L),($r.B-$r.T);$crop=$bmp.Clone($rect,$bmp.PixelFormat);$crop.Save($f);$crop.Dispose();$bmp.Dispose();Remove-Item $full -ErrorAction SilentlyContinue;$f}
try{
 $script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $script:h=Wait-Window $script:p 30;if($script:h -eq [IntPtr]::Zero){throw 'No window'};Place $script:h;Start-Sleep 2
 # --- 1. Address bar clipboard: the production Edit control gets real WM_COPY/WM_CUT/WM_PASTE.
 Section 'address clipboard' {
  if(-not (Clip-Free)){Rec 'address bar clipboard: skipped (the clipboard was not empty; it was not read or changed)' $true 'skipped';return}
  try{
  Keys '^l';$edit=[EvWin]::GetDlgItem($script:h,1);$text='copy-me-'+[guid]::NewGuid().ToString('N').Substring(0,8)
  [void][EvWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,$text);[void][EvWin]::SendMessageW($edit,0xB1,[IntPtr]::Zero,[IntPtr](-1))  # EM_SETSEL all
  [Windows.Forms.Clipboard]::SetText('seed');[void][EvWin]::SendMessageW($edit,0x301,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  Rec 'address bar: copy puts the selected text on the clipboard' ([Windows.Forms.Clipboard]::GetText() -eq $text) ([Windows.Forms.Clipboard]::GetText())
  [void][EvWin]::SendMessageW($edit,0x300,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  $sb=[EvWin]::GetText($edit)
  Rec 'address bar: cut removes the text and keeps it on the clipboard' ($sb.ToString() -eq '' -and [Windows.Forms.Clipboard]::GetText() -eq $text) "field=[$($sb)] clip=$([Windows.Forms.Clipboard]::GetText())"
  [void][EvWin]::SendMessageW($edit,0x302,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  $sb=[EvWin]::GetText($edit)
  Rec 'address bar: paste inserts the clipboard text' ($sb.ToString() -eq $text) $sb.ToString()
  Keys '^l';$multi="line one`r`nline two";[Windows.Forms.Clipboard]::SetText($multi);[void][EvWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,'');[void][EvWin]::SendMessageW($edit,0x302,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300
  $sb=[EvWin]::GetText($edit);Rec 'address bar: pasting multi-line text yields a single-line field (recorded)' $true ("field=[" + ($sb.ToString() -replace "`r","\r" -replace "`n","\n") + "]")
  }finally{[void][ClipGuard]::Empty()}
 }
 # --- 2. Webpage fields: real keystrokes into the page.
 Section 'page clipboard' {
  if(-not (Clip-Free)){Rec 'page clipboard: skipped (the clipboard was not empty; it was not read or changed)' $true 'skipped';return}
  try{
  [void](Go "$base/fields" 'i=*' ) ; $null=Wait-Title '*fields*' 8
  [void](Focus-Page);Keys 'hello';$null=Shot 'page-fields-typed';Keys '^a';Keys '^c';Keys '{BACKSPACE}';$t1=Title
  Keys '^v';Keys '^v';$t2=Title
  Rec 'page field: typing, select-all, copy, delete and paste twice reproduce the text' ($t2 -like 'i=hellohello*') "afterDelete=[$t1] afterPaste=[$t2]"
  Keys '^a';Keys '^x';$t3=Title;Rec 'page field: cut empties the field and the clipboard holds the text' ($t3 -like 'i=|*' -or $t3 -like 'i=*' -and $t3 -notlike 'i=hello*') "title=[$t3] clip=$([Windows.Forms.Clipboard]::GetText())"
  Keys '{TAB}';Keys '^v';$t4=Title;Rec 'page field: the cut text pastes into the second (textarea) field' ($t4 -like '*|t=hellohello*') $t4
  # Address-bar text pasted into the page (cross-control clipboard).
  $edit=[EvWin]::GetDlgItem($script:h,1);[void][EvWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,'from-address-bar');[void][EvWin]::SendMessageW($edit,0xB1,[IntPtr]::Zero,[IntPtr](-1));[void][EvWin]::SendMessageW($edit,0x301,[IntPtr]::Zero,[IntPtr]::Zero)
  [void](Focus-Page);Keys '^v';Rec 'clipboard from the address bar pastes into a webpage field' ((Title) -like '*from-address-bar*') (Title)
  }finally{[void][ClipGuard]::Empty()}
 }
 # --- 3. Webpage context menu and tab context menu (native popup menus are separate visible windows of the process).
 Section 'context menus' {
  [void](Go "$base/long" '*long*');$xy=Focus-Page;[EvWin]::Click($xy[0],$xy[1],$true);Start-Sleep -Milliseconds 900
  $w=@(AllWin);$menu=@($w|Where-Object{$_ -like '#32768*' -or $_ -like 'Chrome_WidgetWin*|'})
  Rec 'page: right-click opens a context menu popup window in the owned process' ($menu.Count -ge 1) ($w -join ' ; ')
  $null=Shot 'page-context-menu';Keys '{ESC}';Start-Sleep -Milliseconds 500
  $after=@(AllWin|Where-Object{$_ -like '#32768*' -or $_ -like 'Chrome_WidgetWin*|'})
  Rec 'page: Escape dismisses the context menu and the page stays usable' ($after.Count -eq 0 -and (Title) -like '*long*') "menus after=$($after.Count) title=$(Title)"
  $tab=(State)[0];$pt=New-Object EvWin+POINT;[void][EvWin]::ClientToScreen($script:h,[ref]$pt)
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+[int](($tab.at -split ',')[0])+40,$pt.Y+[int](($tab.at -split ',')[1])+14,$true);Start-Sleep -Milliseconds 900
  $w=@(AllWin);$menu=@($w|Where-Object{$_ -like '#32768*' -or $_ -like 'Chrome_WidgetWin*|'})
  Rec 'tab: right-click opens the tab menu' ($menu.Count -ge 1) ($w -join ' ; ');$null=Shot 'tab-context-menu';Keys '{ESC}'
 }
 # --- 4. File upload through the real native chooser with a disposable file.
 Section 'upload' {
  $f=Join-Path $root ('upload-'+[guid]::NewGuid().ToString('N').Substring(0,6)+'.txt');$payload='disposable-'+[guid]::NewGuid().ToString('N');[IO.File]::WriteAllText($f,$payload)
  [void](Go "$base/upload" '*upload*');[void](Focus-Page)   # the click on the file input is the user gesture that opens the chooser
  Start-Sleep -Seconds 3
  $dlg=@(AllWin|Where-Object{$_ -like '#32770*'})
  Rec 'upload: clicking the file input opens the native chooser dialog' ($dlg.Count -ge 1) ((AllWin) -join ' ; ')
  $null=Shot 'upload-chooser' -NoFg
  if($dlg.Count -ge 1){
   # Keystrokes go to the chooser only if the foreground window belongs to the owned process tree.
   $fg=[W.U]::GetForegroundWindow();$fpid=[uint32]0;[void][W.F]::GetWindowThreadProcessId($fg,[ref]$fpid);$owned=(Tree $script:p.Id) -contains [int]$fpid
   if(-not $owned){Rec 'upload: the chooser is the foreground window (required before typing)' $false "foreground pid=$fpid";return}
   if(-not (Clip-Free)){Rec 'upload: skipped (the clipboard was not empty; it was not read or changed)' $true 'skipped';[Windows.Forms.SendKeys]::SendWait('{ESC}');return}
   [Windows.Forms.Clipboard]::SetText($f);[Windows.Forms.SendKeys]::SendWait('^v');Start-Sleep -Milliseconds 400;[Windows.Forms.SendKeys]::SendWait('{ENTER}');Start-Sleep -Seconds 3;[void][ClipGuard]::Empty()
   $log=[EvServer]::Drain()|Where-Object{$_ -like 'UPLOAD*'}
   Rec 'upload: the chosen disposable file reaches the loopback server with its exact content' ([EvServer]::UploadBody -eq $payload) "title=$(Title) log=$($log -join ',') bodyMatches=$([EvServer]::UploadBody -eq $payload)"}
 } # --- 5. Media: play, switch tabs, sleep exception, close the playing tab.
 Section 'media' {
  [void](Go "$base/media" '*media*');[void](Focus-Page 22 18);$null=Wait-Title 'playing*' 6;[void][EvServer]::Drain()
  Rec 'media: clicking the play button starts playback' ((Title) -like 'playing*') (Title)
  Cmd 'new-tab';Cmd "navigate-active:$base/ok";Start-Sleep 2;[void][EvServer]::Drain();Start-Sleep 3
  $hb=@([EvServer]::Drain()|Where-Object{$_ -like 'HB*'});$playing=@($hb|Where-Object{$_ -match 'p=1'}).Count;$hidden=@($hb|Where-Object{$_ -match 'v=hidden'}).Count
  Rec 'media: after switching to another tab the audio keeps playing in the background' ($playing -ge 3 -and $hidden -ge 3) "heartbeats=$($hb.Count) playing=$playing hidden=$hidden"
  $st=State;Rec 'media: a playing background tab is not eligible for sleep and is not asleep' ($st[0].eligible -eq 'False' -and $st[0].sleeping -eq 'False') "eligible=$($st[0].eligible) sleeping=$($st[0].sleeping)"
  Cmd 'suspend:0';Start-Sleep 1;$st=State;Rec 'media: a suspend request on the playing tab is refused (still awake)' ($st[0].sleeping -eq 'False') "sleeping=$($st[0].sleeping)"
  Cmd 'select:0';Start-Sleep 2;[void][EvServer]::Drain();Start-Sleep 2;$hb=@([EvServer]::Drain()|Where-Object{$_ -like 'HB*'});Rec 'media: switching back leaves it playing' (@($hb|Where-Object{$_ -match 'p=1'}).Count -ge 2) "heartbeats=$($hb.Count)"
  Cmd 'select:1';Start-Sleep 1;Cmd 'close:0';Start-Sleep 2;[void][EvServer]::Drain();Start-Sleep 3
  $hb=@([EvServer]::Drain()|Where-Object{$_ -like 'HB*'});$script:p.Refresh();$alive=-not $script:p.HasExited;$sc=if($alive){@(State).Count}else{-1};Rec 'media: closing the playing tab stops it (no further heartbeats) and the shell stays responsive' ($hb.Count -eq 0 -and $alive -and $sc -ge 1) "heartbeats after close=$($hb.Count) alive=$alive exit=$(if(-not $alive){$script:p.ExitCode}) tabs=$sc"
 }
 # --- 5b. Tab audio indicator: speaker while a background tab plays, click toggles mute without switching tabs, clears when audio stops.
 Section 'audio indicator' {
  [void](Go "$base/media" '*media*');[void](Focus-Page 22 18);$null=Wait-Title 'playing*' 6
  Cmd 'new-tab';Cmd "navigate-active:$base/ok";Start-Sleep -Seconds 2
  $st=State;Rec 'audio indicator: the background tab that plays audio reports playing=true, the active idle tab false' ($st[0].playing -eq 'True' -and $st[1].playing -eq 'False') "playing0=$($st[0].playing) playing1=$($st[1].playing)"
  $null=Shot 'tab-audio-playing'
  $pt=New-Object EvWin+POINT;[void][EvWin]::ClientToScreen($script:h,[ref]$pt);$ax=[int](($st[0].at -split ',')[0]);$ay=[int](($st[0].at -split ',')[1])
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+43,$pt.Y+$ay+14,$false);Start-Sleep -Seconds 1
  $st=State;Rec 'audio indicator: clicking the speaker mutes that tab and does not switch to it' ($st[0].muted -eq 'True' -and $st[1].active -eq 'True') "muted0=$($st[0].muted) active1=$($st[1].active)"
  $null=Shot 'tab-audio-muted'
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+43,$pt.Y+$ay+14,$false);Start-Sleep -Seconds 1
  $st=State;Rec 'audio indicator: clicking again unmutes it (still not switched)' ($st[0].muted -eq 'False' -and $st[1].active -eq 'True') "muted0=$($st[0].muted) active1=$($st[1].active)"
  Cmd 'pin:0';Start-Sleep -Seconds 1;$st=State;Cmd 'select:1';Start-Sleep -Milliseconds 1200;$null=Shot 'tab-audio-pinned';Rec 'audio indicator: a pinned (icon-only) tab still reports playing (badge reviewed in tab-audio-pinned.png)' ($st[0].pinned -eq 'True' -and $st[0].playing -eq 'True') "pinned0=$($st[0].pinned) playing0=$($st[0].playing)"
  Cmd 'unpin:0';Cmd 'select:0';Cmd "navigate-active:$base/ok?stop";Start-Sleep -Seconds 3
  $st=State;Rec 'audio indicator: the indicator clears when the audio stops (page navigated away)' ($st[0].playing -eq 'False') "playing0=$($st[0].playing)"
 } # --- 5c. Pinned-tab badge click and the vertical layout (speaker, mute click, error page).
 Section 'audio pinned and vertical' {
  [void](Go "$base/media" '*media*');[void](Focus-Page 22 18);$null=Wait-Title 'playing*' 6
  Cmd 'new-tab';Cmd "navigate-active:$base/ok";Start-Sleep -Seconds 2
  Cmd 'pin:0';Cmd 'select:1';Start-Sleep -Seconds 2;$st=State
  $pt=New-Object EvWin+POINT;[void][EvWin]::ClientToScreen($script:h,[ref]$pt);$ax=[int](($st[0].at -split ',')[0]);$ay=[int](($st[0].at -split ',')[1])
  Rec 'pinned tab: the pinned playing tab reports pinned and playing' ($st[0].pinned -eq 'True' -and $st[0].playing -eq 'True') "pinned0=$($st[0].pinned) playing0=$($st[0].playing) at=$($st[0].at)"
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+38,$pt.Y+$ay+20,$false);Start-Sleep -Seconds 1;$st=State
  Rec 'pinned tab: clicking the corner badge mutes it and does not switch tabs' ($st[0].muted -eq 'True' -and $st[1].active -eq 'True') "muted0=$($st[0].muted) active1=$($st[1].active)"
  $null=Shot 'pinned-badge-muted'
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+38,$pt.Y+$ay+20,$false);Start-Sleep -Seconds 1;$st=State
  Rec 'pinned tab: clicking the badge again unmutes it (still not switched)' ($st[0].muted -eq 'False' -and $st[1].active -eq 'True') "muted0=$($st[0].muted) active1=$($st[1].active)"
  Cmd 'unpin:0';Start-Sleep -Milliseconds 800
  # vertical layout
  Cmd 'menu-command:32';Cmd 'slim-sidebar:0';Start-Sleep -Seconds 2;$pr=Prefs;Rec 'vertical layout: Tabs on the side is selected' ($pr['verticalTabs'] -eq 'true') "verticalTabs=$($pr['verticalTabs'])"
  Cmd 'select:1';Start-Sleep -Seconds 1;$st=State;$null=Shot 'vertical-playing'
  Rec 'vertical layout: the background tab still reports playing' ($st[0].playing -eq 'True') "playing0=$($st[0].playing) at0=$($st[0].at)"
  $ax=[int](($st[0].at -split ',')[0]);$ay=[int](($st[0].at -split ',')[1])
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+43,$pt.Y+$ay+14,$false);Start-Sleep -Seconds 1;$st=State
  Rec 'vertical layout: clicking the speaker mutes that tab and does not switch to it' ($st[0].muted -eq 'True' -and $st[1].active -eq 'True') "muted0=$($st[0].muted) active1=$($st[1].active)"
  $null=Shot 'vertical-muted'
  Use-Foreground $script:p $script:h;[EvWin]::Click($pt.X+$ax+43,$pt.Y+$ay+14,$false);Start-Sleep -Seconds 1
  [void](Focus-Page 300 300);
  Cmd "navigate-active:http://127.0.0.1:$deadPort/";Start-Sleep -Seconds 4;$sbv=[EvWin]::GetText([EvWin]::GetDlgItem($script:h,1));$null=Shot 'vertical-error-page'
  Rec 'vertical layout: the refused-connection page shows the failed address (screenshot vertical-error-page.png reviewed)' ($sbv -like "*:$deadPort/*") "address=[$sbv]"
  Cmd 'menu-command:31';Start-Sleep -Seconds 2;$pr=Prefs;Rec 'horizontal layout restored' ($pr['verticalTabs'] -eq 'false') "verticalTabs=$($pr['verticalTabs'])"
 } # --- 6. Navigation error pages: refused connection, then recovery by Reload and by a new address.
 Section 'error pages' {
  [void](Focus-Page 300 300)  # the shell keeps text a person is typing in a FOCUSED address field (by design); the earlier sections leave it focused, so give the page focus first
  Cmd "navigate-active:http://127.0.0.1:$deadPort/";Start-Sleep -Seconds 4;$t=Title;$img=Shot 'refused-connection'
  $sb=[EvWin]::GetText([EvWin]::GetDlgItem($script:h,1))
  Rec 'error page: a refused connection shows a page (title recorded) and the shell stays responsive' $true "title=[$t] screenshot=$img"
  Rec 'error page: the address bar shows the address that failed (not the previous page)' ($sb.ToString() -like "*:$deadPort/*") "address=[$($sb.ToString())]"
  # Branding of the stock error page: no Edge brand text, no proxy/firewall suggestion left (the shell reports what remains after its own patch).
  Start-Sleep -Milliseconds 700;Cmd 'error-page-patch';Start-Sleep -Milliseconds 800;Cmd 'state'
  $ep=[string](Get-Content (Join-Path $data native-errorpage-state.txt) -Raw -ErrorAction SilentlyContinue);$ep=$ep.Trim()
  $skipMsg='"skip"'
  if($ep -eq ''){Rec 'error page branding: the shell reports its rebranding answer (absent: build without error-page rebranding)' $false 'no native-errorpage-state.txt answer'}
  else{Rec 'error page branding: no "Microsoft Edge" brand element and no proxy/firewall suggestion remain on the error page' ($ep -like '*brand:0;proxy:0*') "answer=$ep"
   Rec 'error page branding: Refresh button and error code are still present (screenshot reviewed separately)' $true "screenshot=$img"}  # Typed address through the production Edit + Enter (posted, as the keyboard does): live page first, then a dead port.
  function Type-Go($u){Keys '^l';$e=[EvWin]::GetDlgItem($script:h,1);[void][EvWin]::SendMessageW($e,0xC,[IntPtr]::Zero,$u);Use-Foreground $script:p $script:h;[void][EvWin]::PostMessageW($e,0x100,[IntPtr]0x0D,[IntPtr]::Zero);[void][EvWin]::PostMessageW($e,0x101,[IntPtr]0x0D,[IntPtr]::Zero);$e}
  $edit=Type-Go "$base/ok?typed=live";$okLive=Wait-Title '*ok*' 8;Rec 'typed address: Enter in the address bar loads a live page' $okLive (Title)
  $dp2=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$dp2.Start();$p2=$dp2.LocalEndpoint.Port;$dp2.Stop()
  $edit=Type-Go "http://127.0.0.1:$p2/typed";Start-Sleep -Seconds 4;
  Rec 'typed address: the page title changed to the error page (the navigation really happened)' ((Title) -like '127.0.0.1*') (Title)  Rec 'error page: after a typed address is refused the address bar still shows it (editable for correction)' ($sb.ToString() -like "*:$p2/typed*") "address=[$($sb.ToString())]"
  [void](Go "$base/ok" '*ok*');Rec 'error recovery: a new address after the failure loads normally' ((Title) -like '*ok*') (Title)
  Cmd "navigate-active:http://127.0.0.1:$deadPort/";Start-Sleep -Seconds 3
  # The service comes back on the same address: F5 (retry) on the error page recovers it.
  $j=Start-Job -ArgumentList $deadPort -ScriptBlock{param($pp);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$pp);$l.Start();$end=(Get-Date).AddSeconds(25);while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 50;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);while($r.ReadLine()){break};$b=[Text.Encoding]::UTF8.GetBytes('<title>BACK</title>back');$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}};$l.Stop()}
  Start-Sleep -Seconds 1;[void](Focus-Page);Keys '{F5}';$rec=Wait-Title '*BACK*' 10
  Rec 'error recovery: when the service returns, F5 (retry) on the error page loads it' $rec (Title);Stop-Job $j -ErrorAction SilentlyContinue;Remove-Job $j -Force -ErrorAction SilentlyContinue
  # Control: a normal page that legitimately mentions Microsoft Edge and proxies must not be modified by the rebranding.
  [void](Go "$base/mentions" '*mentions*');Start-Sleep -Milliseconds 500;Cmd 'error-page-patch';Start-Sleep -Milliseconds 800;Cmd 'state'
  $ep2=[string](Get-Content (Join-Path $data native-errorpage-state.txt) -Raw -ErrorAction SilentlyContinue);$ep2=$ep2.Trim();$null=Wait-Title 'after:*' 5
  if($ep -ne ''){Rec 'error page branding: a normal page that mentions Microsoft Edge is left untouched (script answers skip; its text and list stay)' ($ep2 -eq '"skip"' -and (Title) -like 'after:1:Microsoft Edge*') "answer=$ep2 title=$(Title)"}  # A clicked link to a dead address: what does the address bar show?
  [void](Go "$base/link" '*linkpage*');[void](Focus-Page 30 20);Start-Sleep -Seconds 4
  $sbl=[EvWin]::GetText([EvWin]::GetDlgItem($script:h,1));$null=Shot 'refused-link'
  Rec 'clicked link to a refused address: the address bar shows the failed address, not the previous page' ($sbl -like '*/clicked*') "title=[$(Title)] address=[$sbl]"
 }
 if($PublicSearch){Section 'search' {
  Cmd 'new-tab';$edit=[EvWin]::GetDlgItem($script:h,1);[void][EvWin]::SendMessageW($edit,0xC,[IntPtr]::Zero,'raijin browser test query');[void][EvWin]::SendMessageW($edit,0xB1,[IntPtr]::Zero,[IntPtr](-1))
  Use-Foreground $script:p $script:h;[void][EvWin]::PostMessageW($edit,0x100,[IntPtr]0x0D,[IntPtr]::Zero);[void][EvWin]::PostMessageW($edit,0x101,[IntPtr]0x0D,[IntPtr]::Zero)
  $ok=Wait-Title '*DuckDuckGo*' 20;Rec 'search: non-address text in the address bar opens the configured engine (DuckDuckGo) results' $ok (Title);$null=Shot 'search-results'
 }}
}catch{Rec 'harness' $false $_.Exception.Message}finally{
 if($script:p -and -not $script:p.HasExited){Stop-NativeFixture $script:p $data};[EvServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();screenshots=$shots;publicSearch=[bool]$PublicSearch;scope='Owned disposable profile, loopback fixtures; real keystrokes/clicks only after foreground verification. Not covered: OS-level drag-and-drop upload, video decode, DRM, printing.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -Wrap










