[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Raijin's print panel (0.10.177+): Print opens Raijin's own panel over the page with a real preview from the engine's PDF,
# settings change the preview (layout, page range), "Save as PDF" writes a real PDF to an owned path, the panel closes with
# its tab and frees its preview. Owned data folders, a loopback page server and fixture commands; no printer is used.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativePrintWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativePrintWin {
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p,IntPtr after,string cls,string title);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@();$running=[Collections.Generic.List[object]]::new();$memory=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-print-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$p.Refresh();$o.h=$p.MainWindowHandle;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText(($f+'.tmp'),$v);Move-Item -LiteralPath ($f+'.tmp') -Destination $f -Force;for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Panel-State($o,$arg='state'){Cmd $o "print-panel:$arg";Parse ((Get-Content (Join-Path $o.data native-print-state.txt) -Raw).Trim())}
# Waits until the preview is drawn (not busy, an image) or an error shows.
function Wait-Preview($o,[int]$seconds=20){$limit=(Get-Date).AddSeconds($seconds);do{$s=Panel-State $o;if($s.open -eq 'true' -and (($s.busy -eq 'false' -and $s.image -ne '0x0') -or $s.error -eq 'true')){return $s};Start-Sleep -Milliseconds 250}while((Get-Date) -lt $limit);$s}
function Owned-Panel($o){$w=[IntPtr]::Zero;while(($w=[NativePrintWin]::FindWindowExW([IntPtr]::Zero,$w,'RaijinPrintPanel','Print')) -ne 0){[uint32]$id=0;[void][NativePrintWin]::GetWindowThreadProcessId($w,[ref]$id);if($id -eq $o.p.Id){return $w}}}
function Shot($h,$name){$r=New-Object NativePrintWin+RECT;[void][NativePrintWin]::GetWindowRect($h,[ref]$r);$b=New-Object Drawing.Bitmap ([int]($r.R-$r.L)),([int]($r.B-$r.T));$g=[Drawing.Graphics]::FromImage($b);$dc=$g.GetHdc();[void][NativePrintWin]::PrintWindow($h,$dc,2);$g.ReleaseHdc($dc);$g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f}
function Private-MB($o){$o.p.Refresh();[math]::Round($o.p.PrivateMemorySize64/1MB,1)}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
$port=Free-Port
# Three printed pages: a tall document with a heading on each part.
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(6);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$parts=(1..3|%{"<section style='height:900px;border-top:6px solid #3b82f6'><h1>Part $_</h1><p>Raijin print preview fixture.</p></section>"}) -join '';$b=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Print fixture $path</title><body style='margin:0;font-family:sans-serif'>$parts");$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$outDir=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-print-out-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($outDir)
try{
 $base="http://127.0.0.1:$port"
 $o=Start-Owned (New-Data)
 Cmd $o "navigate-active:$base/doc";Start-Sleep 4
 [uint32]$owner=0;[void][NativePrintWin]::GetWindowThreadProcessId($o.h,[ref]$owner)
 Check 'the test is targeting its own browser window' ($owner -eq $o.p.Id) 'owned HWND'
 $before=Private-MB $o
 Cmd $o 'menu-command:13';$s=Wait-Preview $o
 $panel=Owned-Panel $o
 Check 'Print opens Raijin''s print panel, not the system dialog' ($panel -and [NativePrintWin]::IsWindowVisible($panel) -and $s.open -eq 'true') "open=$($s.open) window=$([bool]$panel)"
 Check 'the panel shows a real preview of the printed pages' ($s.error -eq 'false' -and [int]$s.pages -ge 2 -and $s.image -ne '0x0' -and [int]$s.pdfBytes -gt 1000) "pages=$($s.pages) image=$($s.image) pdf=$($s.pdfBytes) status=$($s.status)"
 Check 'Save as PDF is always offered before the printers' ([int]$s.printers -ge 1) "printers=$($s.printers) chosen=$($s.printer)"
 $open=Private-MB $o;$helper=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($o.p.Id)"|?{$_.Name -eq [IO.Path]::GetFileName($NativeExe)});$helperMB=[math]::Round(($helper|%{(Get-Process -Id $_.ProcessId).PrivateMemorySize64}|Measure-Object -Sum).Sum/1MB,1)
 Check 'the preview is drawn by one helper process' ($helper.Count -eq 1) "helpers=$($helper.Count) helperMB=$helperMB"
 $shots+=Shot $panel 'print-panel'
 $w,$h=$s.image -split 'x'|%{[int]$_}
 Cmd $o 'print-panel:next';Start-Sleep 1;$s2=Wait-Preview $o
 Check 'the page arrows show the next page' ($s2.page -eq '2' -and $s2.image -ne '0x0') "page=$($s2.page)"
 Cmd $o 'print-panel:set:landscape=1';Start-Sleep 1;$s3=Wait-Preview $o
 $w3,$h3=$s3.image -split 'x'|%{[int]$_}
 Check 'landscape redraws the preview wider than tall' ($s3.landscape -eq 'true' -and $w3 -gt $h3 -and $w -lt $h) "portrait=$($s.image) landscape=$($s3.image)"
 $shots+=Shot $panel 'print-panel-landscape'
 Cmd $o 'print-panel:set:landscape=0';Cmd $o 'print-panel:set:range=1';Start-Sleep 1;$s4=Wait-Preview $o
 Check 'a page range limits the printed pages' ($s4.pages -eq '1' -and $s4.range -eq '1') "pages=$($s4.pages) range=$($s4.range)"
 Cmd $o 'print-panel:set:more=1';$s5=Panel-State $o
 $shots+=Shot $panel 'print-panel-more'
 Check 'More settings adds the page setup rows' ([int]$s5.rows -gt [int]$s4.rows) "rows $($s4.rows) -> $($s5.rows)"
 Cmd $o 'print-panel:set:printer=Save as PDF';Cmd $o 'print-panel:set:range=';Start-Sleep 1;$null=Wait-Preview $o
 $pdf=Join-Path $outDir 'saved.pdf';Cmd $o "print-panel:save:$pdf";$limit=(Get-Date).AddSeconds(15);while(!(Test-Path $pdf) -and (Get-Date) -lt $limit){Start-Sleep -Milliseconds 200}
 Start-Sleep 1;$s6=Panel-State $o
 $bytes=if(Test-Path $pdf){[IO.File]::ReadAllBytes($pdf)}else{@()}
 Check 'Save as PDF writes a real PDF and closes the panel' ($bytes.Count -gt 1000 -and [Text.Encoding]::ASCII.GetString($bytes,0,4) -eq '%PDF' -and $s6.open -eq 'false' -and $s6.last -like 'saved=*' -and !(Owned-Panel $o)) "bytes=$($bytes.Count) state=$($s6.open) last=$($s6.last)"
 Start-Sleep 2;$after=Private-MB $o
 $memory=@{beforeMB=$before;openMB=$open;helperMB=$helperMB;afterCloseMB=$after}
 $o.p.Refresh();$heavy=@($o.p.Modules|%{$_.ModuleName}|?{$_ -match '^(Windows\.Data\.Pdf|d3d11|d2d1)\.dll$'})
 $kids=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($o.p.Id)"|?{$_.Name -eq [IO.Path]::GetFileName($NativeExe)})
 Check 'the page renderer never loads into the browser and its helper ends with the panel' ($heavy.Count -eq 0 -and $kids.Count -eq 0) "modules=$($heavy -join ',') helpers=$($kids.Count) before=$before open=$open after=$after MB"
 # Switching tabs closes the panel; Escape-equivalent close works and the next print opens again.
 Cmd $o 'menu-command:13';$null=Wait-Preview $o
 Cmd $o "new-tab";Start-Sleep 2;$s7=Panel-State $o
 Check 'the panel closes when its tab is no longer shown' ($s7.open -eq 'false' -and !(Owned-Panel $o)) "open=$($s7.open)"
 Cmd $o 'select:0';Start-Sleep 1;Cmd $o 'menu-command:13';$s8=Wait-Preview $o;Cmd $o 'print-panel:close';$s9=Panel-State $o
 Check 'the panel reopens and closes on request' ($s8.open -eq 'true' -and $s9.open -eq 'false') "open=$($s8.open) closed=$($s9.open)"
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 Remove-Item -LiteralPath $outDir -Recurse -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;memory=$memory;scope='Owned windows/data, a loopback page server and fixture commands. No printer is used; printing to a device and the Windows print dialog are outside this test.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
