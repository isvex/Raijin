param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# A page's <select> list opens under the element after the Raijin window moves (WebView2 must be told the parent window moved:
# ICoreWebView2Controller::NotifyParentWindowPositionChanged on WM_MOVE/WM_MOVING; without it the list opens where the window was).
# Owned disposable data and a loopback page; real mouse clicks only while the owned window is verified foreground; no keystrokes.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -Namespace MoveTest -Name W -MemberDefinition @'
public delegate bool EnumProc(System.IntPtr h, System.IntPtr l);
[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, System.IntPtr l);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool EnumChildWindows(System.IntPtr p, EnumProc f, System.IntPtr l);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out R r);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint p);
[System.Runtime.InteropServices.DllImport("user32.dll", CharSet=System.Runtime.InteropServices.CharSet.Unicode)] public static extern int GetClassNameW(System.IntPtr h, System.Text.StringBuilder s, int n);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern int GetWindowLongW(System.IntPtr h, int i);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern uint GetDpiForWindow(System.IntPtr h);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, System.UIntPtr e);
'@
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests\window-move-'+[Guid]::NewGuid().ToString('N'));$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data)
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop()
$server=Start-Job -ArgumentList $port,$work -ScriptBlock {
 param($port,$work)
 $html='<!doctype html><title>Select</title><body style="margin:0;height:100vh;background:#fff"><select id="s" style="position:fixed;left:200px;top:150px;width:220px;height:30px;font-size:16px"><option>One</option><option>Two</option><option>Three</option><option>Four</option><option>Five</option></select></body>'
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};while($r.ReadLine()){}
  $body=[Text.Encoding]::UTF8.GetBytes($html);$header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Length: $($body.Length)`r`nContent-Type: text/html`r`nConnection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Get-WindowClass($h){$s=New-Object Text.StringBuilder 128;[void][MoveTest.W]::GetClassNameW($h,$s,128);$s.ToString()}
function Viewport($main){$found=[Collections.Generic.List[IntPtr]]::new();[void][MoveTest.W]::EnumChildWindows($main,{param($h,$x) if((Get-WindowClass $h) -eq 'Chrome_RenderWidgetHostHWND' -and [MoveTest.W]::IsWindowVisible($h)){$found.Add($h)};$true},[IntPtr]::Zero);if(!$found.Count){throw 'No visible page surface.'};$r=New-Object MoveTest.W+R;[void][MoveTest.W]::GetWindowRect($found[0],[ref]$r);$r}
# Visible popup windows of the web engine's processes (not Raijin's own process).
function Popups($ids){$list=[Collections.Generic.List[object]]::new();[void][MoveTest.W]::EnumWindows({param($h,$x) $o=[uint32]0;[void][MoveTest.W]::GetWindowThreadProcessId($h,[ref]$o);if($ids -contains [int]$o -and [MoveTest.W]::IsWindowVisible($h) -and ([MoveTest.W]::GetWindowLongW($h,-16) -band 0x80000000)){$r=New-Object MoveTest.W+R;[void][MoveTest.W]::GetWindowRect($h,[ref]$r);$list.Add([pscustomobject]@{hwnd=$h;L=$r.L;T=$r.T;W=$r.Rt-$r.L;H=$r.B-$r.T})};$true},[IntPtr]::Zero);$list}
function Click($h,[int]$x,[int]$y){Use-Foreground $p $h;if([W.U]::GetForegroundWindow() -ne $h){throw 'Owned window not foreground; nothing clicked.'};[void][MoveTest.W]::SetCursorPos($x,$y);Start-Sleep -Milliseconds 80;[MoveTest.W]::mouse_event(2,0,0,0,[UIntPtr]::Zero);Start-Sleep -Milliseconds 60;[MoveTest.W]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}
# Opens the list, returns its offset from the page's top-left (physical pixels), then closes it with a click on blank page.
function OpenList($h){
 $vp=Viewport $h;$s=[MoveTest.W]::GetDpiForWindow($h)/96.0;$ids=@(Tree $p.Id|?{$_ -ne $p.Id});$before=@(Popups $ids|%{$_.hwnd})
 Click $h ([int]($vp.L+310*$s)) ([int]($vp.T+165*$s))
 $pop=$null;for($i=0;$i -lt 20 -and !$pop;$i++){Start-Sleep -Milliseconds 150;$pop=@(Popups $ids|?{$before -notcontains $_.hwnd -and $_.W -gt 50 -and $_.H -gt 30})|Sort-Object H -Descending|Select-Object -First 1}
 $r=if($pop){[pscustomobject]@{dx=$pop.L-$vp.L;dy=$pop.T-$vp.T;selL=[int](200*$s);selB=[int](180*$s);scale=$s;popup="$($pop.L),$($pop.T) $($pop.W)x$($pop.H)";page="$($vp.L),$($vp.T)"}}else{$null}
 Click $h ([int]($vp.L+60*$s)) ([int]($vp.T+400*$s));Start-Sleep -Milliseconds 500
 $r}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $h=Wait-Window $p 40;if($h -eq [IntPtr]::Zero){throw 'Owned HWND not found.'}
 [void][W.U]::ShowWindow($h,9);[void][W.U]::MoveWindow($h,60,60,1100,760,$true);Start-Sleep 2
 Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/select";Start-Sleep 3
 $a=OpenList $h
 Check 'the list opens' ($null -ne $a) 'popup found before moving'
 Check 'before moving, the list opens under the select' ([Math]::Abs($a.dx-$a.selL) -le 12*$a.scale -and $a.dy -ge $a.selB-6*$a.scale -and $a.dy -le $a.selB+24*$a.scale) ($a|ConvertTo-Json -Compress)
 [void][W.U]::MoveWindow($h,380,230,1100,760,$true);Start-Sleep 1
 $b=OpenList $h
 Check 'the list opens after the window moved' ($null -ne $b) 'popup found after moving'
 Check 'after moving, the list opens under the select (same place on the page)' ([Math]::Abs($b.dx-$a.dx) -le 4 -and [Math]::Abs($b.dy-$a.dy) -le 4) ("before="+($a|ConvertTo-Json -Compress)+" after="+($b|ConvertTo-Json -Compress))
 [void][W.U]::MoveWindow($h,120,90,1100,760,$true);Start-Sleep 1
 $c=OpenList $h
 Check 'after a second move, the list still follows' ($null -ne $c -and [Math]::Abs($c.dx-$a.dx) -le 4 -and [Math]::Abs($c.dy-$a.dy) -le 4) ($c|ConvertTo-Json -Compress)
}catch{$failure=$_.Exception.Message}finally{
 if($p){Stop-NativeFixture $p $data};Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 Start-Sleep 1;Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
 [IO.File]::WriteAllText($Output,(@{suite='WindowMove';exe=$NativeExe;failure=$failure;checks=$checks}|ConvertTo-Json -Depth 5))}
if($failure){throw $failure}
