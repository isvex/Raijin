[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The website dark mode repairs (ADR 0096) in the real shell: on a darkened page a multiply-blended badge and a mask icon stay
# visible (also under a style policy that refuses inline styles), the repair leaves no trace when darkening is turned off, and
# returns when it is turned on again. Tints, hidden or large masked elements are left alone. Also: dark text on a mid-bright
# banner or a photograph, shadow roots, same-origin frames, content added later, printing, forced colours and InPrivate. Owned windows, data and a loopback page only; no keys are sent.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeDarkWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeDarkWin {
 delegate bool Enum(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Enum f, IntPtr l);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, string l, uint flags, uint ms, out IntPtr r);
 public static IntPtr Control(IntPtr root, int id){ IntPtr found=IntPtr.Zero; EnumChildWindows(root,(h,l)=>{ if(GetDlgCtrlID(h)==id){found=h;return false;} return true; },IntPtr.Zero); return found; }
 public static string Text(IntPtr h){ var sb=new StringBuilder(64); SendText(h,0x000D,(IntPtr)64,sb); return sb.ToString(); }
 public static void ThemeChanged(IntPtr h){ IntPtr r; SendMessageTimeoutW(h,0x001A,IntPtr.Zero,"ImmersiveColorSet",2,5000,out r); } }
'@}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$script:p=$null;$script:socket=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Free-Port{$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$l.Start();$l.LocalEndpoint.Port}finally{$l.Stop()}}
function Cmd($v){$f=Join-Path $script:data "native-commands-$($script:p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 600}
# 0.9.60+: a page dark by its own design (such as the dark new-tab page) is left as it is; it counts as dark.
function Dark{Cmd 'state';$l=@(Get-Content (Join-Path $script:data native-dark-state.txt));$m=@{};foreach($pair in $l[0] -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};$t0=($l|?{$_ -like 'tab=0;*'});$m.native=($t0 -match 'native=true');$m.tab0=([regex]::Match($t0,'override=([^;]+)').Groups[1].Value);if($m.native){$m.tab0=$m.dark};[pscustomobject]$m}
function Eval($js){$r=Cdp $script:socket ([ref]$script:id) Runtime.evaluate @{expression=$js;returnByValue=$true};$r.result.result.value}
function Media{Eval "matchMedia('(prefers-color-scheme: dark)').matches?'dark':matchMedia('(prefers-color-scheme: light)').matches?'light':'none'"}
function Launch($dir,[switch]$Private){
 $script:data=$dir;$debug=Free-Port;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
 $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
 $script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$dir+'"'),'--test-open-file','--test-eager-home')+$(if($Private){'--private'})) -PassThru;$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old
 $target=$null;for($i=0;$i -lt 80 -and !$target;$i++){Start-Sleep -Milliseconds 250;try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2)|?{$_.type -eq 'page'}|Select-Object -First 1}catch{}}
 if(!$target){throw 'Owned page target unavailable.'}
 $script:socket=[Net.WebSockets.ClientWebSocket]::new();[void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$script:id=0
 for($i=0;$i -lt 60 -and (Eval 'document.readyState') -ne 'complete';$i++){Start-Sleep -Milliseconds 250};Start-Sleep 1
}
function Stop-Browser{if($script:socket){$script:socket.Dispose();$script:socket=$null};if($script:p){Stop-NativeFixture $script:p $script:data;[void]$script:p.WaitForExit(15000);$script:p=$null}}
function Prefs($mode,$from='20:00',$to='07:00'){"RaijinNativePreferences=9`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=$mode`ndarkFrom=$from`nlightFrom=$to`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`n"}
function New-Profile($name,$text){$d=Join-Path $work $name;[void][IO.Directory]::CreateDirectory($d);if($text){[IO.File]::WriteAllText((Join-Path $d native-preferences.v1),$text,[Text.UTF8Encoding]::new($false))};$d}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-repair-'+[guid]::NewGuid().ToString('N'))
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Drawing
$hero=[Drawing.Bitmap]::new(1600,220);$g=[Drawing.Graphics]::FromImage($hero);$g.Clear([Drawing.Color]::FromArgb(236,232,228));$g.Dispose();$ms=[IO.MemoryStream]::new();$hero.Save($ms,[Drawing.Imaging.ImageFormat]::Png);$hero.Dispose();$png=$ms.ToArray()
$mask="url(`"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'><rect width='40' height='40'/></svg>`")"
$html=@"
<!doctype html><meta charset=utf-8><title>repair</title><style nonce=r>body{margin:0;background:#fff;color:#222;font:16px Arial}
#card{position:absolute;left:20px;top:20px;width:200px;height:60px;background:#fff}#blend{mix-blend-mode:multiply}
#badge{display:block;width:120px;height:40px;background:#c8102e}
.u{width:40px;height:40px;background:#202122;-webkit-mask-image:$mask}
#icon{position:absolute;left:20px;top:120px}
#fade{position:absolute;left:20px;top:190px;width:100px;height:40px;background:#202122;-webkit-mask-image:linear-gradient(#000,#000)}
#hidden{display:none}#wide{width:300px}#blue{background:#0645ad}#tint{position:absolute;left:20px;top:250px;width:60px;height:30px;background:#ffe066;mix-blend-mode:multiply}
#banner{position:absolute;left:260px;top:20px;width:300px;height:60px;background:#ffbd14}#banner h3{margin:0;color:#111;font:bold 24px/60px Arial}
#plain{position:absolute;left:260px;top:120px;margin:0;color:#111}
#stage{position:absolute;left:0;top:300px;width:100%;height:220px;background:#fff}#hero{display:block;width:100%;height:220px}#head{position:absolute;left:40px;top:60px;margin:0;color:#0e1726;font:bold 32px Arial}
#host{position:absolute;left:260px;top:170px}#tab{position:absolute;left:500px;top:60px;color:#111}#panel{position:absolute;left:750px;top:40px;width:300px;background:rgba(255,255,255,.75)}#panel h3{margin:0;color:#111}iframe{position:absolute;left:600px;top:20px;width:200px;height:100px;border:0}</style>
<div id=card><div id=blend><span id=badge></span></div></div><span id=icon class=u></span><div id=fade></div><div id=hidden class=u></div><div id=wide class=u></div><div id=blue class=u></div><div id=tint></div>
<div id=banner><h3 id=deal>Build your collection</h3></div><p id=plain>Ordinary dark text</p>
<div id=stage><img id=hero src="/hero.png" alt=""><h2 id=head>Hi there, welcome</h2><span id=tab role=tab>Business</span><div id=panel><h3 id=own>Documentation</h3></div></div>
<div id=host><template shadowrootmode=open><style nonce=r>span{display:block;width:40px;height:40px;background:#202122;-webkit-mask-image:$mask}</style><span></span></template></div>
<iframe src="/frame"></iframe>
"@
$frame='<!doctype html><style nonce=r>body{margin:0;background:#fff}div{mix-blend-mode:multiply}span{display:block;width:80px;height:30px;background:#c8102e}</style><div id=in><span></span></div>'
$port=Free-Port;$gate=[Net.HttpListener]::new();$gate.Prefixes.Add("http://127.0.0.1:$port/");$gate.Start()
$serve=[PowerShell]::Create();[void]$serve.AddScript({param($l,$page,$frame,$png)while($l.IsListening){try{$x=$l.GetContext();$path=$x.Request.Url.AbsolutePath;$b=if($path -eq '/hero.png'){$png}elseif($path -eq '/frame'){$frame}else{$page};$x.Response.ContentType=if($path -eq '/hero.png'){'image/png'}else{'text/html; charset=utf-8'};$x.Response.AddHeader('Content-Security-Policy',"default-src 'none'; style-src 'nonce-r'; img-src 'self' data:; frame-src 'self'");$x.Response.OutputStream.Write($b,0,$b.Length);$x.Response.Close()}catch{break}}}).AddArgument($gate).AddArgument([Text.Encoding]::UTF8.GetBytes($html)).AddArgument([Text.Encoding]::UTF8.GetBytes($frame)).AddArgument($png);[void]$serve.BeginInvoke()
function Pixel($x,$y){$r=Cdp $script:socket ([ref]$script:id) Page.captureScreenshot @{format='png'};$m=[IO.MemoryStream]::new([Convert]::FromBase64String($r.result.data));$b=[Drawing.Bitmap]::new($m);try{$ratio=[double](Eval 'devicePixelRatio');$c=$b.GetPixel([int]($x*$ratio),[int]($y*$ratio));"$($c.R),$($c.G),$($c.B)"}finally{$b.Dispose();$m.Dispose()}}
function State{Eval "getComputedStyle(document.getElementById('blend')).mixBlendMode+' '+getComputedStyle(document.getElementById('icon')).backgroundColor+' sheets='+document.adoptedStyleSheets.length"}
# Text kept in its own colours, the shadow-root icon, the framed blend and the content added after load.
function More{Eval "['deal','head','plain'].map(i=>getComputedStyle(document.getElementById(i)).colorScheme).join('|')+' shadow='+getComputedStyle(document.getElementById('host').shadowRoot.querySelector('span')).backgroundColor+' frame='+getComputedStyle(document.querySelector('iframe').contentDocument.getElementById('in')).mixBlendMode+' later='+(document.getElementById('late')?getComputedStyle(document.getElementById('late')).backgroundColor:'none')"}
$repairedMore='light only|light only|normal shadow=rgb(170, 166, 160) frame=normal later=rgb(170, 166, 160)'
$plainMore='normal|normal|normal shadow=rgb(32, 33, 34) frame=multiply later=rgb(32, 33, 34)'
function AddLater{[void](Eval "if(!document.getElementById('late')){const d=document.createElement('div');d.id='late';d.className='u';document.body.appendChild(d)}");Start-Sleep -Seconds 2}
function Emulate($media,$forced){[void](Cdp $script:socket ([ref]$script:id) Emulation.setEmulatedMedia @{media=$media;features=@(@{name='forced-colors';value=$forced})});Start-Sleep -Milliseconds 800}
function Theme($t){Cmd "dark-system:$t";[NativeDarkWin]::ThemeChanged($script:p.MainWindowHandle);Start-Sleep -Seconds 3}
function Red($rgb){$v=$rgb -split ',';[int]$v[0] -gt 120 -and [int]$v[1] -lt 70}
function LightGrey($rgb){[int](($rgb -split ',')[0]) -gt 130}
# Pixels much darker than what is around them, inside one element: dark text that stayed dark.
function DarkPixels($id){$box=(Eval "JSON.stringify(document.getElementById('$id').getBoundingClientRect())")|ConvertFrom-Json;$r=Cdp $script:socket ([ref]$script:id) Page.captureScreenshot @{format='png'};$m=[IO.MemoryStream]::new([Convert]::FromBase64String($r.result.data));$b=[Drawing.Bitmap]::new($m);try{$ratio=[double](Eval 'devicePixelRatio');$n=0;for($y=[int]($box.y*$ratio);$y -lt [int](($box.y+$box.height)*$ratio);$y+=2){for($x=[int]($box.x*$ratio);$x -lt [int](($box.x+[Math]::Min($box.width,200))*$ratio);$x+=2){$c=$b.GetPixel($x,$y);if($c.R -lt 80 -and $c.G -lt 80 -and $c.B -lt 90){$n++}}};$n}finally{$b.Dispose();$m.Dispose()}}
function Open($path){[void](Cdp $script:socket ([ref]$script:id) Page.navigate @{url="http://127.0.0.1:$port/$path"});Start-Sleep -Seconds 4}
try{
 Launch (New-Profile 'repair' $null);Cmd 'dark-system:dark';[NativeDarkWin]::ThemeChanged($script:p.MainWindowHandle);Start-Sleep -Seconds 1
 Open '';AddLater
 $s=State;$badge=Pixel 60 40;$icon=Pixel 40 140
 Check 'a darkened page keeps its blended badge in colour' ((Red $badge) -and $s -like 'normal *') "badge=$badge $s"
 Check 'a mask icon is painted light on the dark page' (LightGrey $icon) "icon=$icon $s"
 $left=Eval "['fade','hidden','wide','blue','tint'].filter(i=>[...document.getElementById(i).attributes].some(a=>a.name.startsWith('data-x'))).join(' ')"
 $named=Eval "document.documentElement.outerHTML.toLowerCase().includes('raijin')"
 Check 'gradient, hidden, wide and coloured masks and a tint overlay are left alone' ($left -eq '') "marked=$left"
 Check 'no marker names the browser' ("$named" -eq 'False') "named=$named"
 $more=More
 Check 'banner and photograph text, shadow root, frame and later content are repaired' ($more -eq $repairedMore) $more
 $kept=Eval "['tab','own'].map(i=>getComputedStyle(document.getElementById(i)).colorScheme).join('|')"
 Check 'text in a control, or on its own panel above a photograph, is left to the renderer' ($kept -eq 'normal|normal') $kept
 $deal=DarkPixels 'deal';$head=DarkPixels 'head'
 Check 'text on the yellow banner and on the photograph is painted dark' ($deal -gt 40 -and $head -gt 40) "banner=$deal photograph=$head"
 Emulate 'print' 'none';$s=State;Emulate '' 'none'
 Check 'the repairs do not apply when printing' ($s -like 'multiply rgb(32, 33, 34)*') $s
 Emulate '' 'active';$s=State;Emulate '' 'none'
 Check 'the repairs do not apply under forced colours' ($s -like 'multiply *' -and $s -notlike '*170, 166, 160*') $s
 Theme 'light';$s=State;$badge=Pixel 60 40;$icon=Pixel 40 140;$more=More
 $marks=Eval "[document,document.getElementById('host').shadowRoot,document.querySelector('iframe').contentDocument].reduce((n,r)=>n+[...r.querySelectorAll('*')].filter(e=>[...e.attributes].some(a=>a.name.startsWith('data-x'))).length,0)"
 Check 'turning darkening off removes every repair' ($s -eq 'multiply rgb(32, 33, 34) sheets=0' -and $more -eq $plainMore -and (Red $badge) -and -not (LightGrey $icon)) "$s $more"
 Check 'no marker stays on the page' ($marks -eq 0) "marks=$marks"
 Theme 'dark';$s=State;$badge=Pixel 60 40;$icon=Pixel 40 140;$more=More
 Check 'turning darkening on again repairs the shown page again' ((Red $badge) -and (LightGrey $icon) -and $s -like 'normal *sheets=1' -and $more -eq $repairedMore) "$s $more"
 [void](Eval "addEventListener('pageshow',e=>window.cameFromCache=e.persisted)")
 Open 'two';Theme 'light';[void](Eval 'history.back()');Start-Sleep -Seconds 4;$s=State
 $cached=Eval 'String(window.cameFromCache)'
 Check 'going back to a repaired page with darkening off shows no repair' ($s -eq 'multiply rgb(32, 33, 34) sheets=0') "$s fromCache=$cached"
 Stop-Browser
 Launch (New-Profile 'private' $null) -Private;Cmd 'dark-system:dark';[NativeDarkWin]::ThemeChanged($script:p.MainWindowHandle);Start-Sleep -Seconds 1
 Open '';AddLater;$s=State;$more=More;$badge=Pixel 60 40
 Check 'an InPrivate window repairs the same way' ((Red $badge) -and $s -like 'normal *' -and $more -eq $repairedMore) "$s $more"
}catch{$failure=$_.Exception.Message;throw}finally{
 Stop-Browser;$gate.Stop()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray()}|ConvertTo-Json -Depth 4|Set-Content $Output -Encoding UTF8
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success,value -Wrap
