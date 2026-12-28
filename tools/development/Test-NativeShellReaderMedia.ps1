[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native Reader mode and Media controls (0.9.46+), with a loopback server: an article page (navigation text must be
# left out), a page without an article, and a page with a 30-second silent WAV (range requests supported, muted so it
# may play without a gesture). Fixture commands run the same functions as the menu; the media dialog is driven with
# messages to its own controls.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeRmWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativeRmWin {
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-readermedia-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Get-ReaderMedia($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-reader-media-state.txt));@{head=(Parse $l[0]);media=@($l|?{$_ -match '^media='}|%{Parse $_});text=(($l|?{$_ -match '^text='})-replace '^text=','')}}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Dialog($o,$title){for($i=0;$i -lt 40;$i++){$d=[NativeRmWin]::FindWindowW('#32770',$title);if($d -ne 0){$pid2=0;[void][NativeRmWin]::GetWindowThreadProcessId($d,[ref]$pid2);if($pid2 -eq $o.p.Id){return $d}};Start-Sleep -Milliseconds 150};throw "Owned dialog '$title' not found."}
# 30 s of 8 kHz 8-bit mono silence.
$wavFile=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-readermedia-'+[guid]::NewGuid().ToString('N')+'.wav');$n=240000
$ms=New-Object IO.MemoryStream;$w=New-Object IO.BinaryWriter $ms;$w.Write([Text.Encoding]::ASCII.GetBytes('RIFF'));$w.Write([int](36+$n));$w.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '));$w.Write([int]16);$w.Write([int16]1);$w.Write([int16]1);$w.Write([int]8000);$w.Write([int]8000);$w.Write([int16]1);$w.Write([int16]8);$w.Write([Text.Encoding]::ASCII.GetBytes('data'));$w.Write([int]$n);$silence=[byte[]]::new($n);for($k=0;$k -lt $n;$k++){$silence[$k]=128};$w.Write($silence);$w.Flush();[IO.File]::WriteAllBytes($wavFile,$ms.ToArray())
$port=Free-Port
$server=Start-Job -ArgumentList $port,$wavFile -ScriptBlock{param($port,$wavFile);$wav=[IO.File]::ReadAllBytes($wavFile);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$range=$null;while($h=$r.ReadLine()){if($h -match '^Range:\s*bytes=(\d+)-(\d*)'){$range=@([long]$Matches[1],$Matches[2])}};$path=($line -split ' ')[1]
 if($path -eq '/tone.wav'){$start=0;$stop=$wav.Length-1;$status='200 OK';if($range){$start=$range[0];if($range[1]){$stop=[Math]::Min([long]$range[1],$wav.Length-1)};$status='206 Partial Content'};$len=$stop-$start+1
  $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: audio/wav`r`nAccept-Ranges: bytes`r`nContent-Length: $len`r`n$(if($range){"Content-Range: bytes $start-$stop/$($wav.Length)`r`n"})Connection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($wav,[int]$start,[int]$len)}
 else{$body=switch($path){'/article'{"<!doctype html><title>Reader test</title><nav>SITE MENU LINKS</nav><article><h1>The heading</h1>"+((1..6|%{"<p>Paragraph $_ explains something useful in enough words to count as article text for the reader view.</p>"}) -join '')+"</article>"}'/media'{"<!doctype html><title>Media test</title><audio id=a src='/tone.wav' preload=auto muted controls></audio>"}default{"<!doctype html><title>Plain</title><div>short</div>"}}
  $b=[Text.Encoding]::UTF8.GetBytes($body);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length)}}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
try{
 $base="http://127.0.0.1:$port"
 $o=Start-Owned (New-Data)
 Cmd $o "navigate-active:$base/article";Start-Sleep 3;Cmd $o 'reader';Start-Sleep 1;$rm=Get-ReaderMedia $o;$t=Tabs $o
 Check 'Reader mode opens the article text in its own tab' ($rm.head.reader -eq 'shown:6' -and $rm.head.readers -eq '1' -and $t.Count -eq 2 -and $t[1].active -eq 'true') "status=$($rm.head.reader) tabs=$($t.Count)"
 Check 'only article text is shown, without navigation' ($rm.text -like 'The heading\n\nParagraph 1 explains*' -and $rm.text -notlike '*SITE MENU*') ($rm.text.Substring(0,[Math]::Min(80,$rm.text.Length)))
 Cmd $o 'select:0';Cmd $o "navigate-active:$base/plain";Start-Sleep 2;Cmd $o 'reader';Start-Sleep 1;$rm=Get-ReaderMedia $o
 Check 'a page without an article is refused' ($rm.head.reader -eq 'no-article' -and $rm.head.readers -eq '1') $rm.head.reader
 Cmd $o 'close:1';$rm=Get-ReaderMedia $o
 Check 'closing the reader tab releases it' ($rm.head.readers -eq '0') $rm.head.readers
 # Media.
 Cmd $o "navigate-active:$base/media";Start-Sleep 3;Cmd $o 'media-scan';Start-Sleep 1;$m=(Get-ReaderMedia $o).media
 Cmd $o 'media-dialog';$d=Dialog $o 'Media controls'
 $list=[NativeRmWin]::GetDlgItem($d,701);$rows=[int][NativeRmWin]::SendMessageW($list,0x018B,[IntPtr]::Zero,[IntPtr]::Zero)
 Check 'available media shows the list and playback controls' ($rows -eq 1 -and [NativeRmWin]::IsWindowVisible($list) -and [NativeRmWin]::IsWindowVisible([NativeRmWin]::GetDlgItem($d,703))) "rows=$rows"
 [void][NativeRmWin]::SendMessageW($d,0x0111,[IntPtr]2,[IntPtr]::Zero)
 Check 'media controls find the audio with its length' ($m.Count -eq 1 -and $m[0].paused -eq 'true' -and [double]$m[0].duration -ge 29.9 -and $m[0].seekable -eq 'true') "found=$($m.Count) duration=$($m[0].duration) seekable=$($m[0].seekable)"
 Cmd $o 'media:toggle:0';Start-Sleep 2;Cmd $o 'media-scan';Start-Sleep 1;$m=(Get-ReaderMedia $o).media
 Check 'play starts playback' ($m[0].paused -eq 'false' -and [double]$m[0].position -gt 0.5) "paused=$($m[0].paused) position=$($m[0].position)"
 Cmd $o 'media:toggle:0';Cmd $o 'media:forward:0';Start-Sleep 1;Cmd $o 'media-scan';Start-Sleep 1;$f=(Get-ReaderMedia $o).media[0]
 Cmd $o 'media:back:0';Start-Sleep 1;Cmd $o 'media-scan';Start-Sleep 1;$b=(Get-ReaderMedia $o).media[0]
 Check 'pause, forward and back control the position' ($f.paused -eq 'true' -and [double]$f.position -ge 10 -and [double]$b.position -lt [double]$f.position -and [double]$b.position -ge 0) "paused=$($f.paused) forward=$($f.position) back=$($b.position)"
 Cmd $o 'media:mute:0';$m=(Get-ReaderMedia $o).media
 Check 'mute applies to the media tab' ($m[0].muted -eq 'true') "muted=$($m[0].muted)"
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),"about:blank`n");Start-Sleep 2
 Cmd $o 'media-dialog';$d=Dialog $o 'Media controls';Start-Sleep 1;$rows=[int][NativeRmWin]::SendMessageW([NativeRmWin]::GetDlgItem($d,701),0x018B,[IntPtr]::Zero,[IntPtr]::Zero)
 [void][NativeRmWin]::SendMessageW($d,0x0111,[IntPtr]706,[IntPtr]::Zero);Start-Sleep 1;$t=Tabs $o
 Check 'the media dialog lists the playing tab and Go to tab switches to it' ($rows -eq 1 -and ![NativeRmWin]::IsWindow($d) -and $t[0].active -eq 'true') "rows=$rows active=$(($t|?{$_.active -eq 'true'}).tab)"
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue;Remove-Item $wavFile -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and a loopback server only. Fixture commands call the same reader/media functions as the menu; the media dialog is driven with messages to its own controls. Audible playback and real-site players are not checked.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
