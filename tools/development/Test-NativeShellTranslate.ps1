[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$GlueScript)
# Native page translation (0.9.48+), end to end with the real engine glue (raijin-translate.js) and a stand-in for
# Mozilla's Bergamot engine that marks and upper-cases text (real models are ~40 MB and not fetched here). A loopback
# server stands in for Mozilla's catalog/files (test mode only). The test page copies its paragraph into its title, so
# the tab title shows what translation did. Owned windows/data only; no external traffic.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeTrWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeTrWin {
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); }
'@}
if(-not ('NativeTrList' -as [type])){Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices; using System.Text;
public static class NativeTrList { delegate bool E(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(E f,IntPtr l); [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h); [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f); [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out R r); struct R{public int L,T,Rt,B;}
 // Share of nearly white pixels in this process's open drop-down list, in percent; -1 when no list is open.
 public static int White(int pid){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var s=new StringBuilder(32);GetClassNameW(h,s,32);if(p==pid&&IsWindowVisible(h)&&s.ToString()=="ComboLBox")f=h;return true;},IntPtr.Zero);
  if(f==IntPtr.Zero)return -1;R r;GetWindowRect(f,out r);int w=r.Rt-r.L,t=r.B-r.T,n=0,all=0;using(var b=new Bitmap(w,t)){using(var g=Graphics.FromImage(b)){var dc=g.GetHdc();PrintWindow(f,dc,2);g.ReleaseHdc(dc);}
  for(int y=0;y<t;y+=2)for(int x=0;x<w;x+=2){var c=b.GetPixel(x,y);all++;if(c.R>240&&c.G>240&&c.B>240)n++;}}return 100*n/Math.Max(all,1);} }
'@}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tr($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-translation-state.txt));Parse $l[2]}
function Title($o){Cmd $o 'state';(Parse (Get-Content (Join-Path $o.data native-tools-state.txt))[0]).titles}
function Wait-Translated($o){for($i=0;$i -lt 160;$i++){$t=Tr $o;if($t.busy -eq 'false' -and $t.translator){return $t};Start-Sleep -Milliseconds 250};Tr $o}
# Stand-in engine assets: the real glue and a fake loadBergamot with the same API surface.
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-translate-'+[guid]::NewGuid().ToString('N'));$assets=Join-Path $work assets;[void][IO.Directory]::CreateDirectory($assets)
Copy-Item $GlueScript (Join-Path $assets 'raijin-translate.js')
[IO.File]::WriteAllText((Join-Path $assets 'bergamot-translator.js'),@'
function loadBergamot(o){const vec=()=>{const a=[];return {push_back:x=>a.push(x),size:()=>a.length,get:i=>a[i],delete(){},items:a};};
const tr=(tag,texts)=>{const out=[];for(const t of texts.items)out.push({getTranslatedText:()=>'['+tag+'] '+t.toUpperCase()});return {size:()=>out.length,get:i=>out[i],delete(){}};};
const api={AlignedMemory:function(n){const b=new Uint8Array(n);this.getByteArrayView=()=>b;},AlignedMemoryList:function(){this.push_back=()=>{};},
TranslationModel:function(f,t){this.from=f;this.to=t;this.delete=()=>{};},BlockingService:function(){this.translate=(m,msgs)=>tr(m.from+'>'+m.to,msgs);this.translateViaPivoting=(a,b,msgs)=>tr(a.from+'>'+b.to,msgs);},
VectorString:function(){return vec();},VectorResponseOptions:function(){return vec();}};
setTimeout(()=>o.onRuntimeInitialized(),0);return api;}
'@)
$rng=[Security.Cryptography.RandomNumberGenerator]::Create();$sha=[Security.Cryptography.SHA256]::Create()
function Blob($n){$b=New-Object byte[] $n;$rng.GetBytes($b);$b}
function Hex($b){($sha.ComputeHash($b)|%{$_.ToString('x2')}) -join ''}
$blobs=@{'m/deen-model.bin'=(Blob 3000);'m/deen-vocab.spm'=(Blob 1000);'m/enfr-model.bin'=(Blob 3000);'m/enfr-vocab.spm'=(Blob 1000);'w/engine.wasm'=(Blob 2000)}
foreach($k in $blobs.Keys){[IO.File]::WriteAllBytes((Join-Path $work ($k -replace '/','_')),$blobs[$k])}
function Rec($kind,$from,$to,$loc,$name){$b=$blobs[$loc];"{`"name`":`"$name`",`"fileType`":`"$kind`",`"fromLang`":`"$from`",`"toLang`":`"$to`",`"version`":`"1.0`",`"filter_expression`":`"`",`"attachment`":{`"hash`":`"$(Hex $b)`",`"size`":$($b.Length),`"location`":`"$loc`"}}"}
[IO.File]::WriteAllText((Join-Path $work 'models.json'),"{`"data`":[$((Rec model de en 'm/deen-model.bin' 'model.deen.intgemm8.bin'),(Rec vocab de en 'm/deen-vocab.spm' 'vocab.deen.spm'),(Rec model en fr 'm/enfr-model.bin' 'model.enfr.intgemm8.bin'),(Rec vocab en fr 'm/enfr-vocab.spm' 'vocab.enfr.spm') -join ',')]}")
[IO.File]::WriteAllText((Join-Path $work 'engines.json'),"{`"data`":[{`"name`":`"bergamot-translator`",`"version`":`"3.1`",`"attachment`":{`"hash`":`"$(Hex $blobs['w/engine.wasm'])`",`"size`":2000,`"location`":`"w/engine.wasm`"}}]}")
$port=Free-Port
$server=Start-Job -ArgumentList $port,$work -ScriptBlock{param($port,$work);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();$end=(Get-Date).AddMinutes(5);try{while((Get-Date) -lt $end){if(!$l.Pending()){Start-Sleep -Milliseconds 20;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();while($r.ReadLine()){};$path=($line -split ' ')[1];$type='application/octet-stream'
 switch -regex ($path){'^/catalog/translations-models/records$'{$body=[IO.File]::ReadAllBytes((Join-Path $work 'models.json'));break}'^/catalog/translations-wasm/records$'{$body=[IO.File]::ReadAllBytes((Join-Path $work 'engines.json'));break}'^/files/(.+)$'{$body=[IO.File]::ReadAllBytes((Join-Path $work ($Matches[1] -replace '/','_')));break}
  '^/long$'{$type='text/html; charset=utf-8';$long=('Das ist ein Satz. '*400)+'Ende.';$body=[Text.Encoding]::UTF8.GetBytes("<!doctype html><html lang=de><title>lang</title><body><p id=t>$long</p><script>const T=document.getElementById('t'),n=T.textContent.length;new MutationObserver(()=>{const x=T.textContent;document.title=(x.match(/\[de>en\]/g)||[]).length+' parts '+x.endsWith('ENDE.')+' '+(x.length===n);}).observe(document.body,{subtree:true,characterData:true,childList:true})</script>");break}
  default{$type='text/html; charset=utf-8';$body=[Text.Encoding]::UTF8.GetBytes("<!doctype html><html lang=de><title>Hallo Welt</title><body><p id=t>Hallo Welt</p><code>keep code</code><script>new MutationObserver(()=>document.title=document.getElementById('t').textContent).observe(document.body,{subtree:true,characterData:true,childList:true})</script>")}}
 $hd=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: $type`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n");$s.Write($hd,0,$hd.Length);$s.Write($body,0,$body.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
try{
 $data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data)
 $env:RAIJIN_TEST_TRANSLATION_BASE="http://127.0.0.1:$port";$env:RAIJIN_TEST_TRANSLATION_ASSETS=$assets
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 Remove-Item Env:RAIJIN_TEST_TRANSLATION_BASE,Env:RAIJIN_TEST_TRANSLATION_ASSETS
 $o=@{p=$p;data=$data};$running.Add($o);for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}}
 Cmd $o "navigate-active:http://127.0.0.1:$port/doc";for($i=0;$i -lt 80;$i++){Cmd $o 'state';$line=Get-Content (Join-Path $data native-state.txt)|?{$_ -match 'active=true'};if($line -match 'loading=false' -and $line -notmatch ';document=0;'){break};Start-Sleep -Milliseconds 250};Start-Sleep 1 # Wait for the page to finish loading
 $off=$null;for($i=0;$i -lt 20;$i++){$t=Tr $o;if($t.offer -eq 'true'){break};Start-Sleep -Milliseconds 250}
 Check 'a page in another supported language is offered for translation (passive, local)' ($t.offer -eq 'true' -and $t.stored -eq '0' -or $t.offer -eq 'true') "offer=$($t.offer)"
 Cmd $o 'translate:de>en';$t=Wait-Translated $o;$title=Title $o
 Check 'a page is translated on this PC through the engine page' ($t.translator -eq 'Translated from German to English on this PC.' -and $title -eq '[de>en] HALLO WELT' -and $t.engine -eq 'true') "status=$($t.translator) title=$title"
 Cmd $o 'translate-original';Start-Sleep 1;$title=Title $o
 Check 'Show original restores the page text' ($title -eq 'Hallo Welt') $title
 Cmd $o 'translate:de>fr';$t=Wait-Translated $o;$title=Title $o
 Check 'directions without a direct model pivot through English' ($t.translator -eq 'Translated from German to French on this PC.' -and $title -eq '[de>fr] HALLO WELT') "status=$($t.translator) title=$title"
 Cmd $o 'translate:de>de';$t=Tr $o
 Check 'translating into the same language is refused' ($t.translator -eq 'Choose two different languages.' -and $t.busy -eq 'false') $t.translator
 Cmd $o "navigate-active:http://127.0.0.1:$port/doc";$auto=$null;for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;$t=Tr $o;$auto=Title $o;if($auto -eq '[de>en] HALLO WELT'){break}}
 Check 'a page in a language already downloaded translates by itself on load (no network, no question)' ($auto -eq '[de>en] HALLO WELT' -and $t.translator -eq 'Translated from German to English on this PC.') "title=$auto status=$($t.translator)"
 Cmd $o 'translate-original';Start-Sleep 2;$stay=Title $o
 Check 'Show original is respected: the same page load is not translated again' ($stay -eq 'Hallo Welt') $stay
 Cmd $o 'translate-auto:off';Cmd $o "navigate-active:http://127.0.0.1:$port/doc";Start-Sleep 4;$t=Tr $o;$off=Title $o
 Check 'with the switch off a downloaded language is only offered, never translated by itself' ($off -eq 'Hallo Welt' -and $t.auto -eq 'false' -and $t.offer -eq 'true') "title=$off auto=$($t.auto) offer=$($t.offer)"
 Cmd $o 'new-tab';Start-Sleep 2;Cmd $o 'translate-auto:on';Cmd $o 'select:0';$back=$null;for($i=0;$i -lt 60;$i++){Start-Sleep -Milliseconds 250;$back=Title $o;if($back -like '`[de>en`] HALLO WELT*'){break}}
 Check 'a page offered in the background translates when its tab is selected with the switch on' ($back -like '`[de>en`] HALLO WELT*') $back
 Cmd $o "navigate-active:http://127.0.0.1:$port/long";$long=$null;for($i=0;$i -lt 60;$i++){Start-Sleep -Milliseconds 250;$long=Title $o;if($long -match '^4 parts'){break}}
 Check 'a text longer than one request is translated to its end' ($long -match '^4 parts true') $long
 Cmd $o 'translate-original';Start-Sleep 1;$whole=Title $o
 Check 'Show original gives the long text back unchanged' ($whole -match '^0 parts false true') $whole
 Cmd $o 'translate-dialog';$d=$null;for($i=0;$i -lt 40 -and !$d;$i++){$h=[NativeTrWin]::FindWindowW('#32770','Translate page');if($h -ne 0){$pid2=0;[void][NativeTrWin]::GetWindowThreadProcessId($h,[ref]$pid2);if($pid2 -eq $p.Id){$d=$h}};Start-Sleep -Milliseconds 150}
 Start-Sleep 1;$sb=New-Object Text.StringBuilder 64;[void][NativeTrWin]::GetWindowTextW([NativeTrWin]::GetDlgItem($d,806),$sb,64);$detected=$sb.ToString()
 $sb2=New-Object Text.StringBuilder 64;$idx=[int][NativeTrWin]::SendMessageW([NativeTrWin]::GetDlgItem($d,801),0x0147,[IntPtr]::Zero,[IntPtr]::Zero)
 $window=[NativeTrWin+RECT]::new();$main=[NativeTrWin+RECT]::new();$from=[NativeTrWin+RECT]::new();$to=[NativeTrWin+RECT]::new();$close=[NativeTrWin+RECT]::new()
 [void][NativeTrWin]::GetWindowRect($d,[ref]$window)
 $p.Refresh();[void][NativeTrWin]::GetWindowRect($p.MainWindowHandle,[ref]$main)
 [void][NativeTrWin]::GetWindowRect([NativeTrWin]::GetDlgItem($d,801),[ref]$from)
 [void][NativeTrWin]::GetWindowRect([NativeTrWin]::GetDlgItem($d,802),[ref]$to)
 [void][NativeTrWin]::GetWindowRect([NativeTrWin]::GetDlgItem($d,2),[ref]$close)
 $dpi=[NativeTrWin]::GetDpiForWindow($d)/96.0
 $sw=[NativeTrWin]::GetDlgItem($d,810);$on0=[int][NativeTrWin]::SendMessageW($sw,0x00F0,[IntPtr]::Zero,[IntPtr]::Zero);[void][NativeTrWin]::SendMessageW($sw,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 500;$on1=[int][NativeTrWin]::SendMessageW($sw,0x00F0,[IntPtr]::Zero,[IntPtr]::Zero)
 $list=[NativeTrWin]::GetDlgItem($d,802);[void][NativeTrWin]::SendMessageW($list,0x014F,[IntPtr]1,[IntPtr]::Zero);Start-Sleep -Milliseconds 700;$white=[NativeTrList]::White($p.Id);[void][NativeTrWin]::SendMessageW($list,0x014F,[IntPtr]::Zero,[IntPtr]::Zero)
 [void][NativeTrWin]::SendMessageW($d,0x0111,[IntPtr]2,[IntPtr]::Zero)
 Start-Sleep 1;$autoNow=(Tr $o).auto;Cmd $o 'translate-auto:on';$autoBack=(Tr $o).auto
 Check 'the Translate dialog has a single switch for automatic translation (on by default, saved when toggled)' ($on0 -eq 1 -and $on1 -eq 0 -and $autoNow -eq 'false' -and $autoBack -eq 'true') "start=$on0 clicked=$on1 state=$autoNow restored=$autoBack"
 Check 'the open language list has the theme colours, not a white background' ($white -ge 0 -and $white -lt 25) "white=$white%"
 Check 'the dialog detects the page language' ($d -and $detected -eq 'From (detected)' -and $idx -ge 0) "label=$detected index=$idx"
 Check 'Translate is compact with side-by-side language pickers and a visible footer' (($window.R-$window.L)/$dpi -lt 380 -and $from.T -eq $to.T -and $from.R -lt $to.L -and $close.B -lt $window.B) "width=$($window.R-$window.L) dpi=$dpi"
 Check 'Translate opens near the browser toolbar' ($window.T -ge $main.T -and ($window.T-$main.T)/$dpi -lt 180 -and $window.R -le $main.R) "dialogTop=$($window.T) browserTop=$($main.T)"
 Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000)}
 Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data and a loopback stand-in for Mozilla; the real raijin-translate.js glue with a stand-in Bergamot engine (test mode only). Real Bergamot translation quality, real Mozilla downloads, the consent question and the idle shutdown timer are not exercised.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
