[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate,
 # Fault-injection build of the same source: the normal build accepts `--open-file <path>` only as the exact handler command line
 # (no --data-dir), so the local-document check needs the owned test build to stay inside a disposable profile.
 [string]$FaultExe)
# PDF documents in the built-in WebView2 viewer, OWNED loopback fixtures and an owned local file only, no keystrokes.
# The fixture PDF carries an Info /Title; the viewer shows it as the tab title only after it has parsed the document, so the title
# proves the PDF opened in the viewer (not as a download, not as raw bytes). Checks: a served PDF opens in the tab and records no
# download; a PDF whose address carries tracking parameters still opens; a PDF in a frame of a page opens; the tab finishes loading;
# with -FaultExe, a local .pdf handed over as Windows does (--open-file) opens. -InPrivate runs the served checks in a private window.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$title='Raijin PDF Fixture'
function New-PdfBytes([string]$docTitle){
 $objs=@('<< /Type /Catalog /Pages 2 0 R >>','<< /Type /Pages /Kids [3 0 R] /Count 1 >>','<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>')
 $text='BT /F1 18 Tf 30 100 Td (Raijin fixture) Tj ET'
 $objs+="<< /Length $($text.Length) >>`nstream`n$text`nendstream"
 $objs+='<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'
 $objs+="<< /Title ($docTitle) >>"
 $sb=[Text.StringBuilder]::new("%PDF-1.4`n");$offsets=@()
 for($i=0;$i -lt $objs.Count;$i++){$offsets+=$sb.Length;[void]$sb.Append("$($i+1) 0 obj`n$($objs[$i])`nendobj`n")}
 $xref=$sb.Length;[void]$sb.Append("xref`n0 $($objs.Count+1)`n0000000000 65535 f `n")
 foreach($o in $offsets){[void]$sb.Append(("{0:D10} 00000 n `n" -f $o))} # each xref entry is exactly 20 bytes
 [void]$sb.Append("trailer`n<< /Size $($objs.Count+1) /Root 1 0 R /Info $($objs.Count) 0 R >>`nstartxref`n$xref`n%%EOF`n")
 [Text.Encoding]::ASCII.GetBytes($sb.ToString())
}
if(-not('PdfServer' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Net;using System.Net.Sockets;using System.Text;using System.Threading;using System.IO;
public static class PdfServer{
 static TcpListener l; public static byte[] Pdf; public static int Hits;
 public static int Start(){l=new TcpListener(IPAddress.Loopback,0);l.Start();var t=new Thread(()=>{while(true){TcpClient c;try{c=l.AcceptTcpClient();}catch{return;}var x=c;ThreadPool.QueueUserWorkItem(_=>Handle(x));}});t.IsBackground=true;t.Start();return ((IPEndPoint)l.LocalEndpoint).Port;}
 public static void Stop(){try{l.Stop();}catch{}}
 static void Handle(TcpClient c){try{using(c){var s=c.GetStream();var r=new StreamReader(s);var line=r.ReadLine();if(line==null)return;string h;while((h=r.ReadLine())!=null&&h.Length>0){}
  var p=line.Split(' ')[1];byte[] b;string type;
  if(p.StartsWith("/doc")){Interlocked.Increment(ref Hits);b=Pdf;type="application/pdf";}
  else if(p.StartsWith("/frame")){b=Encoding.UTF8.GetBytes("<title>PDF frame host</title><iframe src='/doc.pdf' width=600 height=400></iframe>");type="text/html";}
  else{b=Encoding.UTF8.GetBytes("<title>idle</title>");type="text/html";}
  var head=Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: "+type+"\r\nContent-Length: "+b.Length+"\r\nConnection: close\r\n\r\n");s.Write(head,0,head.Length);s.Write(b,0,b.Length);}}catch{}}
}
"@}
if(-not('PdfDlg' -as [type])){Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;using System.Text;
public static class PdfDlg{
 delegate bool Proc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(Proc f,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p,Proc f,IntPtr l);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 static string Cls(IntPtr h){var s=new StringBuilder(256);GetClassName(h,s,256);return s.ToString();}
 // A visible dialog (#32770) of one of the given processes whose title is one of the given titles.
 public static IntPtr Find(int[] pids,string[] titles){IntPtr hit=IntPtr.Zero;EnumWindows((h,l)=>{uint pid;GetWindowThreadProcessId(h,out pid);
  if(Array.IndexOf(pids,(int)pid)>=0&&IsWindowVisible(h)&&Cls(h)=="#32770"){var t=new StringBuilder(256);GetWindowText(h,t,256);if(Array.IndexOf(titles,t.ToString())>=0){hit=h;return false;}}return true;},IntPtr.Zero);return hit;}
 // File name box of the common Save dialog (control 0x47C, an editable combo) gets the path; then the dialog's OK command.
 public static bool SaveTo(IntPtr dlg,string path){if(dlg==IntPtr.Zero)return false;IntPtr box=IntPtr.Zero;
  EnumChildWindows(dlg,(h,l)=>{if(GetDlgCtrlID(h)==0x47C){box=h;return false;}return true;},IntPtr.Zero);
  if(box==IntPtr.Zero)EnumChildWindows(dlg,(h,l)=>{if(Cls(h)=="Edit"&&GetDlgCtrlID(h)==0x3E9){box=h;return false;}return true;},IntPtr.Zero); // newer layout: the name box is Edit 1001 inside a combo
  if(box==IntPtr.Zero)return false;
  IntPtr edit=box;if(Cls(box)!="Edit"){edit=IntPtr.Zero;EnumChildWindows(box,(h,l)=>{if(Cls(h)=="Edit"){edit=h;return false;}return true;},IntPtr.Zero);}if(edit==IntPtr.Zero)return false;
  SendMessage(edit,0x000C,IntPtr.Zero,path);IntPtr ok=IntPtr.Zero;
  EnumChildWindows(dlg,(h,l)=>{if(Cls(h)=="Button"&&GetDlgCtrlID(h)==1){ok=h;return false;}return true;},IntPtr.Zero);
  return ok!=IntPtr.Zero&&PostMessage(ok,0x00F5,IntPtr.Zero,IntPtr.Zero);} // BM_CLICK on the dialog's own Save button
 public static string Children(IntPtr dlg){var sb=new StringBuilder();EnumChildWindows(dlg,(h,l)=>{if(sb.Length<1500)sb.Append(Cls(h)+":"+GetDlgCtrlID(h).ToString("X")+" ");return true;},IntPtr.Zero);return sb.ToString();}
 public static void Cancel(IntPtr dlg){if(dlg!=IntPtr.Zero)PostMessage(dlg,0x0111,(IntPtr)2,IntPtr.Zero);}
}
"@}
if(-not('PdfDlgPid' -as [type])){Add-Type -Namespace '' -Name PdfDlgPid -MemberDefinition '[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);'}
[PdfServer]::Pdf=New-PdfBytes $title;$port=[PdfServer]::Start();$base="http://127.0.0.1:$port"
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$owned=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function New-Profile{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-pdf-'+[guid]::NewGuid().ToString('N')+'/data');[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Shell($exe,$data,[string[]]$extra){$p=Start-Process $exe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file')+@($extra|Where-Object{$_})) -PassThru;$owned.Add(@{p=$p;data=$data});if((Wait-Window $p 30) -eq [IntPtr]::Zero){throw 'No window'};$p}
function Titles($p,$data){Send-NativeCommand $p $data 'state';Start-Sleep -Milliseconds 400;((Get-Content (Join-Path $data native-tools-state.txt) -TotalCount 1) -split 'titles=',2)[1]}
function Tab0($p,$data){$l=@(Get-Content (Join-Path $data native-state.txt)|Where-Object{$_ -match '^tab=0;'})[0];$m=@{};foreach($kv in $l -split ';'){$k,$v=$kv -split '=',2;$m[$k]=$v};$m}
function Downloads($data){@(Get-Content (Join-Path $data native-downloads-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -like 'd=*' }).Count} # download records only; the panel's header line appears whenever 'state' runs
function Dock($p,$data){Send-NativeCommand $p $data 'pdf-bar:state';Start-Sleep -Milliseconds 300;$m=@{};foreach($kv in ((Get-Content (Join-Path $data native-pdf-bar-state.txt) -Raw).Trim() -split ';')){$k,$v=$kv -split '=',2;$m[$k]=$v};$m}
function Wait-Title($p,$data,$want,$sec=20){$t='';for($i=0;$i -lt $sec*2;$i++){$t=Titles $p $data;if($t -like "*$want*"){return $t};Start-Sleep -Milliseconds 100};$t}
$mode=if($InPrivate){@('--inprivate')}else{@()}
try{
 $data=New-Profile;$p=Start-Shell $NativeExe $data $mode;Start-Sleep 3
 for($i=0;$i -lt 40;$i++){try{Send-NativeCommand $p $data 'state';break}catch{Start-Sleep -Milliseconds 250}}
 $downloadsBefore=Downloads $data
 Send-NativeCommand $p $data "navigate-active:$base/doc.pdf"
 $t=Wait-Title $p $data $title
 Check 'served PDF opens in the built-in viewer (viewer shows the document title)' ($t -like "*$title*") "titles=$t hits=$([PdfServer]::Hits)"
 Start-Sleep 2;Send-NativeCommand $p $data 'state';Start-Sleep -Milliseconds 400;$tab=Tab0 $p $data
 Check 'the PDF tab finishes loading (no stuck spinner)' ($tab.loading -eq 'False') "loading=$($tab.loading) epoch=$($tab.epoch)"
 Check 'opening a PDF does not start a download' ((Downloads $data) -eq $downloadsBefore) "records before=$downloadsBefore after=$(Downloads $data)"
 # Raijin's PDF dock replaces the viewer's own toolbar (every viewer toolbar item is hidden through the engine setting).
 $d=Dock $p $data
 Check 'Raijin''s PDF dock shows on the PDF tab' ($d.pdf -eq 'true' -and $d.shown -eq 'true' -and $d.zoom -eq '100%') "pdf=$($d.pdf) shown=$($d.shown) zoom=$($d.zoom) title=$($d.title)"
 Send-NativeCommand $p $data 'pdf-bar:zoom-in';Start-Sleep -Milliseconds 500;$d=Dock $p $data
 Check 'the dock zooms the document in' ($d.zoom -eq '110%') "zoom=$($d.zoom)"
 Send-NativeCommand $p $data 'pdf-bar:fit';Start-Sleep -Milliseconds 500;$d=Dock $p $data
 Check 'Fit returns the document to its default zoom' ($d.zoom -eq '100%') "zoom=$($d.zoom)"
 $hits=[PdfServer]::Hits;Send-NativeCommand $p $data "navigate-active:$base/frame";[void](Wait-Title $p $data 'PDF frame host')
 $frameOk=$false;for($i=0;$i -lt 40 -and !$frameOk;$i++){Start-Sleep -Milliseconds 250;$frameOk=[PdfServer]::Hits -gt $hits -and (Titles $p $data) -like '*PDF frame host*'}
 Check 'a PDF inside a page frame is fetched and the page stays intact' $frameOk "hits=$([PdfServer]::Hits) before=$hits"
 $d=Dock $p $data
 Check 'the dock hides on a page that only embeds a PDF' ($d.shown -eq 'false') "pdf=$($d.pdf) shown=$($d.shown)"
 Send-NativeCommand $p $data "navigate-active:$base/doc2.pdf?utm_source=fixture&utm_medium=test&fbclid=abc"
 $t=Wait-Title $p $data $title
 Check 'a PDF link with tracking parameters still opens in the viewer' ($t -like "*$title*") "titles=$t"
 Check 'still no download after all PDF navigations' ((Downloads $data) -eq $downloadsBefore) "records=$(Downloads $data)"
 Stop-NativeFixture $p $data;Start-Sleep 2
 if($FaultExe -and !$InPrivate){
  $doc=Join-Path (Split-Path $data) 'Owned fixture document.pdf';[IO.File]::WriteAllBytes($doc,(New-PdfBytes 'Raijin Local PDF'))
  # For file: documents the viewer titles the tab with the file name, not the PDF's Info /Title, so the tab title cannot tell success
  # from "We can't open this file". The viewer's own target (read from this owned window's debug endpoint, no page access) keeps its
  # internal address as its title until the document has parsed; afterwards it carries the document name (checked against a broken PDF).
  $dbg=9400+(Get-Random -Maximum 400);$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$dbg"
  try{$data2=New-Profile;$p2=Start-Shell $FaultExe $data2 @('--open-file',('"'+$doc+'"'))}finally{Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue}
  $viewer=$null;for($i=0;$i -lt 50 -and !$viewer;$i++){Start-Sleep -Milliseconds 500;try{$viewer=@((Invoke-RestMethod "http://127.0.0.1:$dbg/json" -TimeoutSec 3)|Where-Object{$_.url -match '/edge_pdf/' -and $_.title -and $_.title -ne $_.url})[0]}catch{}}
  Check 'a local .pdf handed over like Windows does (--open-file) opens and parses in the viewer' ($viewer -and $viewer.title -eq 'Owned fixture document.pdf') "viewer=$($viewer.title) tab=$(Titles $p2 $data2)"
  Stop-NativeFixture $p2 $data2
 }
 if(!$InPrivate){
  # The dock's Save, Print and Find. Save opens the engine's Save As dialog, owned by this profile's processes; it is found by process
  # (never by title alone) and driven only with window messages to that dialog. Print opens Raijin's print panel, which is closed unused.
  # --test-download-save-dialog keeps Raijin's real "ask where to save" prompt (off by default since 2026-12-17; the flag turns it on) instead of the fixture's owned downloads folder.
  $data3=New-Profile;$p3=Start-Shell $NativeExe $data3 @('--test-download-save-dialog')
  Start-Sleep 3;for($i=0;$i -lt 40;$i++){try{Send-NativeCommand $p3 $data3 'state';break}catch{Start-Sleep -Milliseconds 250}}
  Send-NativeCommand $p3 $data3 "navigate-active:$base/doc.pdf";[void](Wait-Title $p3 $data3 $title);Start-Sleep 2
  function Dialog($titles,$sec){$tree=@(Tree $p3.Id);for($i=0;$i -lt $sec*4;$i++){$found=[PdfDlg]::Find([int[]]$tree,[string[]]$titles);if($found -ne [IntPtr]::Zero){return $found};Start-Sleep -Milliseconds 250;if($i % 8 -eq 0){$tree=@(Tree $p3.Id)}};[IntPtr]::Zero}
  Send-NativeCommand $p3 $data3 'pdf-bar:find';Start-Sleep -Milliseconds 500;Send-NativeCommand $p3 $data3 'find-bar:state';Start-Sleep -Milliseconds 300
  $f=(Get-Content (Join-Path $data3 native-find-state.txt) -Raw).Trim()
  Check 'the dock''s Find opens Raijin''s find bar on the PDF' ($f -like 'find=true*') $f
  Send-NativeCommand $p3 $data3 'find-bar:close'
  $saved=Join-Path (Split-Path $data3) 'saved\Saved fixture.pdf';[void][IO.Directory]::CreateDirectory((Split-Path $saved))
  # Save As blocks until it closes, so the command is written without waiting for it to be picked up.
  $cmdFile=Join-Path $data3 "native-commands-$($p3.Id).txt";[IO.File]::WriteAllText(($cmdFile+'.tmp'),'pdf-bar:save');Move-Item -LiteralPath ($cmdFile+'.tmp') -Destination $cmdFile -Force
  $dlg=Dialog @('Save As') 20
  Check 'the dock''s Save opens a Save As dialog owned by this window''s engine' ($dlg -ne [IntPtr]::Zero) "dialog=$dlg"
  $sent=$false;for($i=0;$i -lt 20 -and !$sent;$i++){Start-Sleep -Milliseconds 250;$sent=[PdfDlg]::SaveTo($dlg,$saved)} # the dialog builds its controls after it appears
  Check 'the Save As dialog accepts an owned path and saves' $sent $(if($sent){$saved}else{[PdfDlg]::Children($dlg)})
  # One question only: after Save As, Raijin must not ask again with its download prompt.
  Start-Sleep 2;$second=Dialog @('Save As','Save download') 4 # 'Save download' is Raijin's own download prompt
  if($second -ne [IntPtr]::Zero){$s2=$false;for($i=0;$i -lt 20 -and !$s2;$i++){Start-Sleep -Milliseconds 250;$s2=[PdfDlg]::SaveTo($second,$saved)}}
  Check 'saving from the dock asks where to save only once' ($second -eq [IntPtr]::Zero) $(if($second -ne [IntPtr]::Zero){'a second prompt appeared'}else{'none'})
  $ok=$false;for($i=0;$i -lt 40 -and !$ok;$i++){Start-Sleep -Milliseconds 250;$ok=(Test-Path $saved) -and (Get-Item $saved).Length -gt 0}
  $same=$ok -and ([BitConverter]::ToString([IO.File]::ReadAllBytes($saved)) -eq [BitConverter]::ToString([PdfServer]::Pdf))
  Check 'the saved file is the exact PDF that was opened' $same "exists=$ok bytes=$(if($ok){(Get-Item $saved).Length}) expected=$([PdfServer]::Pdf.Length) inFolder=$((Get-ChildItem (Split-Path $saved) -ErrorAction SilentlyContinue|ForEach-Object Name) -join ',')"
  $d=Dock $p3 $data3
  Check 'the dock records a successful save' ($d.save -eq '0') "save=$($d.save)"
  Send-NativeCommand $p3 $data3 'pdf-bar:print';Start-Sleep 2;Send-NativeCommand $p3 $data3 'print-panel:state';Start-Sleep -Milliseconds 300
  $pp=(Get-Content (Join-Path $data3 native-print-state.txt) -Raw).Trim()
  Check 'the dock''s Print opens Raijin''s print panel (nothing printed)' ($pp -match '(^|;)open=true') $pp
  Send-NativeCommand $p3 $data3 'print-panel:close'
  Stop-NativeFixture $p3 $data3
 }
}catch{$failure=$_.Exception.Message}finally{
 foreach($o in $owned){try{Stop-NativeFixture $o.p $o.data}catch{}}
 # A modal print or save dialog can keep this profile's engine alive after the window closes: end only processes of these owned profiles.
 foreach($o in $owned){$dir=Split-Path $o.data;Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($dir)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}}
 [PdfServer]::Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;faultSha256=$(if($FaultExe){(Get-FileHash $FaultExe).Hash});inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Owned loopback PDF fixtures and an owned local PDF in disposable profiles; no keystrokes, no personal profile. Dock Print/Save/Find are pressed through the owned command channel; the Save As dialog is found by owning process and driven with window messages only (Save to an owned path, Print only Cancel).'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
if($failure){throw $failure}
