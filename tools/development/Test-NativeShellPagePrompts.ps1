[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Raijin's own website dialogs, sign-in box, find bar and link address chip (0.10.178+), replacing the engine's Edge-style ones.
# Owned data folders and a loopback fixture site; pages report their results back to the fixture server. Answers go through the
# test channel (page-dialog:, find-bar:, link-chip); screenshots are composited from the owned windows only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.Drawing
if(-not ('NativePromptWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices;
public static class NativePromptWin {
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p,IntPtr after,string cls,string title);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; } }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$shots=@();$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-prompts-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$p.Refresh();$o.h=$p.MainWindowHandle;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText(($f+'.tmp'),$v);Move-Item -LiteralPath ($f+'.tmp') -Destination $f -Force;for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Dialog($o,$arg='state'){Cmd $o "page-dialog:$arg";Parse ((Get-Content (Join-Path $o.data native-page-dialog-state.txt) -Raw).Trim())}
function Find($o,$arg='state'){Cmd $o "find-bar:$arg";Parse ((Get-Content (Join-Path $o.data native-find-state.txt) -Raw).Trim())}
function Chip($o){Cmd $o 'link-chip';Parse ((Get-Content (Join-Path $o.data native-link-chip-state.txt) -Raw).Trim())}
function Wait-Dialog($o,[int]$seconds=10){$limit=(Get-Date).AddSeconds($seconds);do{$s=Dialog $o;if($s.shown -eq 'true'){return $s};Start-Sleep -Milliseconds 200}while((Get-Date) -lt $limit);$s}
function Report($key,[int]$seconds=10){$limit=(Get-Date).AddSeconds($seconds);do{if(Test-Path $reports){$hit=@(Get-Content $reports|?{$_ -like "$key=*"});if($hit){return ($hit[-1] -split '=',2)[1]}};Start-Sleep -Milliseconds 200}while((Get-Date) -lt $limit);$null}
# The owned windows of the test browser (main window plus its visible owned popups), composited for a screenshot.
function Owned-Popups($o){$list=@();$w=[IntPtr]::Zero;while(($w=[NativePromptWin]::FindWindowExW([IntPtr]::Zero,$w,[NullString]::Value,[NullString]::Value)) -ne 0){[uint32]$id=0;[void][NativePromptWin]::GetWindowThreadProcessId($w,[ref]$id);if($id -eq $o.p.Id -and $w -ne $o.h -and [NativePromptWin]::IsWindowVisible($w) -and [NativePromptWin]::GetWindow($w,4) -eq $o.h){$list+=$w}};[array]::Reverse($list);$list}
function Shot($o,$name){
 $r=New-Object NativePromptWin+RECT;[void][NativePromptWin]::GetWindowRect($o.h,[ref]$r)
 $b=New-Object Drawing.Bitmap ([int]($r.R-$r.L)),([int]($r.B-$r.T));$g=[Drawing.Graphics]::FromImage($b)
 $dc=$g.GetHdc();[void][NativePromptWin]::PrintWindow($o.h,$dc,2);$g.ReleaseHdc($dc)
 foreach($w in Owned-Popups $o){$q=New-Object NativePromptWin+RECT;[void][NativePromptWin]::GetWindowRect($w,[ref]$q);if($q.R-$q.L -lt 2){continue};$pb=New-Object Drawing.Bitmap ([int]($q.R-$q.L)),([int]($q.B-$q.T));$pg=[Drawing.Graphics]::FromImage($pb);$pdc=$pg.GetHdc();[void][NativePromptWin]::PrintWindow($w,$pdc,2);$pg.ReleaseHdc($pdc);$pg.Dispose();$g.DrawImage($pb,$q.L-$r.L,$q.T-$r.T);$pb.Dispose()}
 $g.Dispose();$f=Join-Path (Split-Path $Output) "$name.png";$b.Save($f);$b.Dispose();$f
}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
$port=Free-Port
$reports=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-prompts-reports-'+[guid]::NewGuid().ToString('N')+'.txt')
$serve={param($port,$reports);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(6);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$auth='';while($h=$r.ReadLine()){if($h -like 'Authorization:*'){$auth=$h.Substring(14).Trim()}};$path=($line -split ' ')[1]
 $report="<script>function report(k,v){new Image().src='/report?'+k+'='+encodeURIComponent(v)}</script>";$status='200 OK';$extra=''
 $html=switch -Wildcard ($path){
  '/report?*' {Add-Content -LiteralPath $reports -Value ([uri]::UnescapeDataString($path.Substring(8)));'ok'}
  '/alert' {"<!doctype html><title>Alert fixture</title>$report<h1>Alert fixture</h1><script>setTimeout(()=>{alert('Hello from the Raijin fixture.');report('alert','closed')},400)</script>"}
  '/confirm' {"<!doctype html><title>Confirm fixture</title>$report<h1>Confirm</h1><script>setTimeout(()=>{report('confirm1',confirm('Delete the sample item?'));report('confirm2',confirm('Really?'))},400)</script>"}
  '/prompt' {"<!doctype html><title>Prompt fixture</title>$report<h1>Prompt</h1><script>setTimeout(()=>report('prompt',prompt('What should we call you?','Kumo')),400)</script>"}
  '/spam' {"<!doctype html><title>Spam fixture</title>$report<h1>Spam</h1><script>setTimeout(()=>{let n=0;for(let i=0;i<5;i++){alert('Annoying '+i);n++};report('spam',n)},400)</script>"}
  '/find' {"<!doctype html><title>Find fixture</title><h1>Find</h1><p>needle one</p><p>haystack needle two</p><p>more hay and a needle three</p>"}
  '/link' {"<!doctype html><title>Link fixture</title><p><a id=l href='http://127.0.0.1:$port/a-very/long/destination/page?with=parameters'>A link</a></p><script>setTimeout(()=>document.getElementById('l').focus(),400)</script>"}
  '/auth-two' {$status='401 Unauthorized';$extra="WWW-Authenticate: Basic realm=`"Two`"`r`n";'<!doctype html><title>Unauthorized</title>no'}
  '/auth' {if($auth -eq 'Basic '+[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes('kumo:raijin-test'))){"<!doctype html><title>Signed in</title>$report<h1>Signed in</h1><script>report('auth','ok')</script>"}else{$status='401 Unauthorized';$extra="WWW-Authenticate: Basic realm=`"Fixture`"`r`n";'<!doctype html><title>Unauthorized</title>no'}}
  default {'<!doctype html><title>t</title>'}
 }
 $b=[Text.Encoding]::UTF8.GetBytes($html);$hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: text/html`r`n$extra"+"Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
$server=Start-Job -ArgumentList $port,$reports -ScriptBlock $serve
$port2=Free-Port;$server2=Start-Job -ArgumentList $port2,$reports -ScriptBlock $serve
try{
 $base="http://127.0.0.1:$port"
 $o=Start-Owned (New-Data)
 [uint32]$owner=0;[void][NativePromptWin]::GetWindowThreadProcessId($o.h,[ref]$owner)
 Check 'the test is targeting its own browser window' ($owner -eq $o.p.Id) 'owned HWND'
 # Alert
 Cmd $o "navigate-active:$base/alert";$s=Wait-Dialog $o 12
 Check 'an alert opens Raijin''s flyout naming the site' ($s.shown -eq 'true' -and $s.heading -eq '127.0.0.1:'+$port+' says' -and $s.fields -eq '0' -and $s.block -eq 'false') "shown=$($s.shown) heading=$($s.heading)"
 $shots+=Shot $o 'dialog-alert'
 $s=Dialog $o 'ok'
 Check 'OK closes the alert and the page continues' ((Report 'alert') -eq 'closed' -and $s.shown -eq 'false') "report=$(Report 'alert' 1) shown=$($s.shown)"
 # Confirm: OK then Cancel
 Cmd $o "navigate-active:$base/confirm";$null=Wait-Dialog $o 12;$null=Dialog $o 'ok';$s2=Wait-Dialog $o 5
 Check 'the second dialog from a site offers Block more' ($s2.shown -eq 'true' -and $s2.block -eq 'true') "block=$($s2.block)"
 $null=Dialog $o 'cancel'
 Check 'confirm returns OK and Cancel as answered' ((Report 'confirm1') -eq 'true' -and (Report 'confirm2') -eq 'false') "1=$(Report 'confirm1' 1) 2=$(Report 'confirm2' 1)"
 # Prompt
 Cmd $o "navigate-active:$base/prompt";$s=Wait-Dialog $o 12
 Check 'a prompt has one text box with the page''s suggestion' ($s.fields -eq '1') "fields=$($s.fields)"
 $shots+=Shot $o 'dialog-prompt'
 $null=Dialog $o 'text=Raijin tester';$null=Dialog $o 'ok'
 Check 'the prompt answer reaches the page' ((Report 'prompt') -eq 'Raijin tester') "report=$(Report 'prompt' 1)"
 # Spam: block more
 Cmd $o "navigate-active:$base/spam";$null=Wait-Dialog $o 12;$null=Dialog $o 'ok';$s=Wait-Dialog $o 5
 $shots+=Shot $o 'dialog-block-more'
 $null=Dialog $o 'block'
 Check 'Block more dismisses the rest of the site''s dialogs' ((Report 'spam') -eq '5' -and (Dialog $o).shown -eq 'false') "report=$(Report 'spam' 1)"
 # Sign-in
 Cmd $o "navigate-active:$base/auth";$s=Wait-Dialog $o 12
 Check 'a site sign-in opens Raijin''s flyout with user name and password' ($s.shown -eq 'true' -and $s.heading -eq "Sign in to 127.0.0.1:$port" -and $s.fields -eq '2') "heading=$($s.heading) fields=$($s.fields)"
 Start-Sleep 1;Cmd $o state;$ep=Get-Content (Join-Path $o.data native-errorpage-state.txt) -Raw -ErrorAction SilentlyContinue
 Check 'the page under the sign-in box is not dressed as a failed load' ($ep -notlike '*raijin:1*') "errorpage=$ep"
 $null=Dialog $o 'text=kumo';$null=Dialog $o 'password=raijin-test'
 $shots+=Shot $o 'dialog-sign-in'
 $null=Dialog $o 'ok'
 Check 'the sign-in reaches the site' ((Report 'auth' 12) -eq 'ok') "report=$(Report 'auth' 1)"
 # Find bar
 Cmd $o "navigate-active:$base/find";Start-Sleep 3
 Cmd $o 'menu-command:12';$f=Find $o
 Check 'Find on page opens Raijin''s find bar with the cursor in it' ($f.find -eq 'true' -and $f.focus -eq 'true') "find=$($f.find) focus=$($f.focus)"
 $null=Find $o 'type:needle';Start-Sleep 1;$f=Find $o
 Check 'the find bar counts the matches' ($f.count -eq '3' -and $f.label -match '^\d of 3$') "count=$($f.count) label=$($f.label)"
 $shots+=Shot $o 'find-bar'
 $i1=$f.index;$null=Find $o 'next';Start-Sleep 1;$f2=Find $o
 Check 'next moves to the following match' ($f2.index -ne $i1 -and $f2.count -eq '3') "index $i1 -> $($f2.index)"
 $null=Find $o 'type:zzzz-not-here';Start-Sleep 1;$f=Find $o
 Check 'no matches says so' ($f.label -eq 'No results') "label=$($f.label)"
 $null=Find $o 'close';$f=Find $o
 Check 'closing the find bar ends the search' ($f.find -eq 'false') "find=$($f.find)"
 # Link chip
 Cmd $o "navigate-active:$base/link";Start-Sleep 3
 $limit=(Get-Date).AddSeconds(6);do{$c=Chip $o;if($c.chip -eq 'true'){break};Start-Sleep -Milliseconds 250}while((Get-Date) -lt $limit)
 Check 'a focused link shows Raijin''s address chip with its destination' ($c.chip -eq 'true' -and $c.text -like "*127.0.0.1:$port/a-very/long/destination*") "chip=$($c.chip) text=$($c.text)"
 $shots+=Shot $o 'link-chip'
 Cmd $o 'new-tab';Start-Sleep 1;$c=Chip $o
 Check 'the chip goes away with its tab' ($c.chip -eq 'false') "chip=$($c.chip)"
 Stop-Owned $o
 # Two tabs waiting to sign in: the box on screen always belongs to the shown tab (its answer must never reach another site).
 $o=Start-Owned (New-Data)
 Cmd $o "navigate-active:$base/auth-two";$s=Wait-Dialog $o 12
 Check 'the first tab asks to sign in' ($s.heading -eq "Sign in to 127.0.0.1:$port") "heading=$($s.heading)"
 Cmd $o 'new-tab';Cmd $o "navigate-active:http://127.0.0.1:$port2/auth-two";Start-Sleep 2;$s=Wait-Dialog $o 12
 Check 'the second tab shows its own sign-in box' ($s.heading -eq "Sign in to 127.0.0.1:$port2" -and $s.waiting -eq '2') "heading=$($s.heading) waiting=$($s.waiting)"
 Cmd $o 'select-tab:0';Start-Sleep 1;$s=Wait-Dialog $o 5
 Check 'switching back shows the first tab''s box, not the other site''s' ($s.shown -eq 'true' -and $s.heading -eq "Sign in to 127.0.0.1:$port") "heading=$($s.heading)"
 Cmd $o 'select-tab:1';Start-Sleep 1;$s=Wait-Dialog $o 5
 Check 'and switching again shows the second site''s box' ($s.heading -eq "Sign in to 127.0.0.1:$port2") "heading=$($s.heading)"
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 Stop-Job $server,$server2 -ErrorAction SilentlyContinue;Remove-Job $server,$server2 -Force -ErrorAction SilentlyContinue
 Remove-Item -LiteralPath $reports -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();screenshots=$shots;scope='Owned windows/data and a loopback fixture site; answers through the test channel. Real mouse hover and keyboard typing are outside this test (a focused link stands in for a hovered one).'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
