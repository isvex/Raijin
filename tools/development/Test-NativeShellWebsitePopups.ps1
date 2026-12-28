[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$InPrivate)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use a fresh evidence output.'}
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ShieldProbe {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h,uint message,IntPtr w,IntPtr l);
    public static bool Click(uint expectedPid,string cls,int x,int y) {
        IntPtr h=IntPtr.Zero;
        while((h=FindWindowExW(IntPtr.Zero,h,cls,null))!=IntPtr.Zero) {
            uint pid; GetWindowThreadProcessId(h,out pid);
            if(pid!=expectedPid) continue;
            var point=(IntPtr)((y<<16)|(x&65535));
            return PostMessageW(h,0x201,(IntPtr)1,point) && PostMessageW(h,0x202,IntPtr.Zero,point);
        }
        return false;
    }
}
'@
function Free-Port {
    $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    try {$listener.Start();$listener.LocalEndpoint.Port} finally {$listener.Stop()}
}
$port=Free-Port
$debug=Free-Port
$base="http://127.0.0.1:$port"
$alternate="http://localhost:$port"
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-popups-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($data)
$filterDir=Join-Path $data NativeFilters
[void][IO.Directory]::CreateDirectory($filterDir)
$assets=Join-Path (Split-Path -Parent $NativeExe) Assets
$ruleFloors=Get-Content -LiteralPath (Join-Path $assets UnifiedRules.provenance.json) -Raw | ConvertFrom-Json
$ruleText=[IO.File]::ReadAllText((Join-Path $assets UnifiedRules.txt))
$ruleBytes=[Text.Encoding]::UTF8.GetBytes($ruleText + "`n" + '||localhost^*/once-listed$popup' + "`n" + '||127.0.0.1^*/click-ad$popup' + "`n")
$now=[DateTimeOffset]::UtcNow
# Load the fixture rule through the same checksummed snapshot that the browser reads at startup.
$prefix=[Collections.Generic.List[byte]]::new()
$prefix.AddRange([Text.Encoding]::ASCII.GetBytes('RAIJIN02'))
foreach($n in @($ruleFloors.easyList,$ruleFloors.easyPrivacy,$now.ToUnixTimeSeconds(),$now.AddHours(1).ToUnixTimeSeconds())){
    $prefix.AddRange([BitConverter]::GetBytes([long]$n))
}
$prefix.AddRange([BitConverter]::GetBytes([int]$ruleBytes.Length))
$hasher=[Security.Cryptography.SHA256]::Create()
try {$digest=[BitConverter]::ToString($hasher.ComputeHash([byte[]]($prefix.ToArray()+$ruleBytes))).Replace('-','')} finally {$hasher.Dispose()}
$prefix.AddRange([Text.Encoding]::ASCII.GetBytes($digest))
$prefix.AddRange($ruleBytes)
[IO.File]::WriteAllBytes((Join-Path $filterDir native-rules.snapshot),$prefix.ToArray())
$server=Start-Job -ArgumentList $port,$data -ScriptBlock {
    param($port,$data)
    $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port)
    $listener.Start()
    [IO.File]::WriteAllText((Join-Path $data ready.txt),'ready')
    try {
        while($true){
            if(!$listener.Pending()){Start-Sleep -Milliseconds 15;continue}
            $client=$listener.AcceptTcpClient();$client.ReceiveTimeout=1000
            try {
                $stream=$client.GetStream()
                $stream.ReadTimeout=2000
                $reader=[IO.StreamReader]::new($stream)
                $request=$reader.ReadLine()
                while($reader.ReadLine()){}
                if(!$request){continue}
                $path=($request -split ' ')[1]
                [IO.File]::AppendAllText((Join-Path $data requests.txt),$path + [Environment]::NewLine)
                $body="<title>Popup fixture $path</title>"
                if($path -eq '/opener'){
                    $body+=@"
<style>body{margin:0} a,iframe{position:absolute;left:10px;top:10px;width:220px;height:70px}</style>
<a id="player" href="/player" target="_blank">Player source</a>
<script>player.addEventListener('click',()=>window.open('/click-ad','_blank'));</script>
"@
                }
                if($path -eq '/same-site'){
                    $body+='<iframe src="/link-frame?same-site" style="position:absolute;left:10px;top:10px;width:220px;height:70px;border:0"></iframe>'
                }
                if($path -in '/link-frame','/link-frame?same-site'){
                    $destination=if($path -eq '/link-frame'){ '/frame-link-target' }else{ '/frame-link-target?same-site' }
                    $body+=@"
<a id="away" href="$destination" target="_blank" style="display:block;width:160px;height:40px">Add another account</a>
"@
                }
                if($path -eq '/slow-opener'){
                    $body+='<img src="/slow-resource"><p>Sign-in fixture</p>'
                }
                if($path -eq '/slow-resource'){Start-Sleep -Seconds 5}
                if($path -like '/authorize?*' -and $path -notlike '*state=*'){
                    $body+="<iframe src='http://localhost:$port/popup-frame-identity'></iframe>"
                }
                if($path -eq '/popup-frame-identity'){
                    $body+='<script>fetch("/popup-frame-ready?edge="+navigator.userAgentData.brands.some(b=>b.brand==="Microsoft Edge"))</script>'
                }
                if($path -eq '/frame'){
                    $body+=@'
<button style="width:160px;height:40px" onclick="fetch('/frame-clicked');window.open('/frame-popup','_blank')">Open</button>
'@
                }
                $extra=''
                if($path -match '^/(popup-file\.txt|later-file\.txt|popup-tool\.exe|redirect-file\.txt)$'){$body='fixture file';$extra="Content-Disposition: attachment; filename=$($Matches[1])`r`n"}
                $status='200 OK'
                if($path -eq '/popup-redirect'){$status='302 Found';$body='';$extra="Location: /redirect-file.txt`r`n"} # Google Drive sends its download address on through redirects
                $bytes=[Text.Encoding]::UTF8.GetBytes($body)
                $header=[Text.Encoding]::ASCII.GetBytes(("HTTP/1.1 {3}{0}Content-Type: text/html; charset=utf-8{0}Content-Length: {1}{0}{2}Connection: close{0}{0}" -f [Environment]::NewLine,$bytes.Length,$extra,$status))
                $stream.Write($header,0,$header.Length)
                $stream.Write($bytes,0,$bytes.Length)
            } catch {[IO.File]::AppendAllText((Join-Path $data fixture-errors.txt), $_.Exception.Message + [Environment]::NewLine)} finally {$client.Dispose()}
        }
    } finally {$listener.Stop()}
}
$checks=[Collections.Generic.List[object]]::new()
$oldArgs=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$p=$null
$socket=$null
$failure=$null
$script:seq=0
function Check($name,$ok) {
    $checks.Add(@{name=$name;success=[bool]$ok})
    if(!$ok){throw "Failed: $name"}
}
function Wait-For($condition,$name) {
    for($i=0;$i -lt 80;$i++){
        if(& $condition){return}
        Start-Sleep -Milliseconds 125
    }
    throw "Timed out: $name"
}
function Command($command) {
    $path=Join-Path $data "native-commands-$($p.Id).txt"
    [IO.File]::WriteAllText($path,$command)
    Wait-For {!(Test-Path $path)} $command
    Start-Sleep -Milliseconds 300
}
function Snapshot {
    Command state
    Get-Content (Join-Path $data native-popup-state.txt) -Raw
}
function Click-Shield {
    Command state
    $state=Get-Content (Join-Path $data native-chrome-state.txt) -First 1
    $rect=[regex]::Match($state,'(?:^|;)shield=([\d,]+)').Groups[1].Value -split ','
    if($rect.Count -ne 4){throw 'Shield toolbar rectangle missing'}
    Click-OwnedRect 'RaijinNativeShell' $rect
}
function Click-OwnedRect($class,$rect) {
    $x=[int](([int]$rect[0]+[int]$rect[2])/2)
    $y=[int](([int]$rect[1]+[int]$rect[3])/2)
    if(![ShieldProbe]::Click($p.Id,$class,$x,$y)){throw "Owned $class click failed"}
}
function Pages {
    @((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2) | Where-Object type -eq page)
}
function Eval($expression,[bool]$gesture=$false) {
    $r=Cdp $socket ([ref]$script:seq) Runtime.evaluate @{expression=$expression;returnByValue=$true;userGesture=$gesture}
    if($r.error -or $r.result.exceptionDetails){throw "Fixture evaluation failed: $expression"}
    $r.result.result.value
}
function Open-Page($url) {
    Command "navigate-active:$url"
    Wait-For { (Eval 'location.href') -eq $url -and (Eval 'document.readyState') -eq 'complete' } $url
    Wait-For { Command state; (Get-Content (Join-Path $data native-state.txt) -Raw) -match 'active=true;home=false;.*loading=false;' } 'host document ready'
}
function Click($x,$y,$target=$socket) {
    $move=Cdp $target ([ref]$script:seq) Input.dispatchMouseEvent @{type='mouseMoved';x=$x;y=$y;button='none'}
    if($move.error){throw 'Fixture mouse movement failed.'}
    foreach($kind in 'mousePressed','mouseReleased'){
        $buttons=if($kind -eq 'mousePressed'){1}else{0}
        $r=Cdp $target ([ref]$script:seq) Input.dispatchMouseEvent @{type=$kind;x=$x;y=$y;button='left';buttons=$buttons;clickCount=1}
        if($r.error){throw "Fixture mouse dispatch failed: $kind"}
    }
}
function Click-Until($x,$y,$condition,$name,$target=$socket) {
    # WebView2 can drop a pointer sequence while its off-process hit test is still settling.
    for($attempt=0;$attempt -lt 3;$attempt++) {
        if(& $condition){return}
        Click $x $y $target
        Start-Sleep -Milliseconds 450
    }
    Wait-For $condition $name
}
function Owned-Frame($url) {
    @((Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2) |
        Where-Object { $_.type -eq 'iframe' -and $_.url -eq $url }) | Select-Object -First 1
}
function Requested($path) {
    $requests=Join-Path $data requests.txt
    (Test-Path $requests) -and ((Get-Content $requests) -contains $path)
}
function One-Page {
    @(Pages).Count -eq 1
}
function Start-Owned([bool]$privateMode=[bool]$InPrivate) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug --no-proxy-server"
    try {
        $mode=if($privateMode){@('--inprivate')}else{@()}
        Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-download-check=keep')+$mode) -PassThru
    } finally {$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$oldArgs}
}
function Connect-Owned {
    Wait-For {try { @(Pages).Count -gt 0 } catch {$false}} 'CDP page'
    Connect-Page (Pages | Select-Object -First 1)
}
function Connect-Page($page) {
    $connection=[Net.WebSockets.ClientWebSocket]::new()
    [void]$connection.ConnectAsync([Uri]$page.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $connection
}
try {
    Wait-For {Test-Path (Join-Path $data ready.txt)} 'fixture server'
    $p=Start-Owned
    $socket=Connect-Owned
    # Load both same-origin documents together so the iframe starts with the registered page scripts.
    Open-Page "$base/same-site"
    Wait-For {Eval 'document.elementFromPoint(40,30)?.tagName === "IFRAME" && document.querySelector("iframe").contentDocument?.elementFromPoint(30,20)?.id === "away"'} 'same-site frame and its link are laid out'
    Click-Until 40 30 {(Eval 'location.href') -eq "$base/frame-link-target?same-site"} 'a same-site frame link to the whole tab'
    Check 'an unsandboxed same-site frame link opens in the whole tab' ((One-Page) -and (Eval 'location.href') -eq "$base/frame-link-target?same-site")
    Open-Page "$base/opener"
    [void](Eval "document.body.innerHTML='<iframe sandbox=allow-scripts src=$alternate/link-frame style=position:absolute;left:10px;top:10px;width:220px;height:70px;border:0></iframe>';true")
    Wait-For {Requested '/link-frame'} 'sandboxed cross-site link frame'
    Wait-For {Owned-Frame "$alternate/link-frame"} 'sandboxed frame DevTools target'
    $frameSocket=Connect-Page (Owned-Frame "$alternate/link-frame")
    try {
        Wait-For {
            $ready=Cdp $frameSocket ([ref]$script:seq) Runtime.evaluate @{
                expression='document.elementFromPoint(30,20)?.id === "away"';returnByValue=$true
            }
            $ready.result.result.value
        } 'sandboxed frame link is laid out'
        # Dispatch to the owned child rather than relying on the top-level cross-process hit test.
        Click-Until 30 20 {Requested '/frame-link-target'} 'sandboxed frame navigates itself' $frameSocket
    } finally {$frameSocket.Dispose()}
    Check 'a sandboxed cross-site frame can follow its link without taking over the tab' ((One-Page) -and (Eval 'location.pathname') -eq '/opener') 'existing tab stayed on the opener'
    Open-Page "$base/opener"
    # Sign-in windows ("Sign in with Google" and the like) and other windows open from the person's click; listed adverts do not.
    $signIn='/authorize?client_id=raijin-test&redirect_uri=http%3A%2F%2Flocalhost%2Fdone&response_type=code'
    function Close-SignIn($destination) {
        # The server records a request before Chromium commits the popup's destination URL.
        Wait-For { @(Pages | Where-Object url -eq $destination).Count -eq 1 } 'sign-in window committed'
        $popupSocket=Connect-Page (Pages | Where-Object url -eq $destination)
        try {
            $close=Cdp $popupSocket ([ref]$script:seq) Runtime.evaluate @{
                expression='setTimeout(()=>window.close(),100);true';returnByValue=$true
            }
            if($close.error -or $close.result.exceptionDetails){throw 'Sign-in window could not be closed by its script.'}
        } finally {$popupSocket.Dispose()}
        Wait-For {One-Page} 'sign-in window closed'
    }
    [void](Eval "window.open('$signIn','_blank','popup');true" $true)
    Wait-For {Requested $signIn} 'sign-in window request'
    Wait-For {@(Pages).Count -eq 2} 'sign-in window'
    Check 'a sign-in window opened by a click opens' ((Requested $signIn) -and @(Pages).Count -eq 2 -and (Eval 'location.pathname') -eq '/opener')
    Wait-For {Requested '/popup-frame-ready?edge=true'} 'sign-in popup frame identity'
    Check 'a cross-site frame in a sign-in popup sees the expected website identity' (Requested '/popup-frame-ready?edge=true')
    Close-SignIn "$base$signIn"
    Command "navigate-active:$base/slow-opener"
    Wait-For {(Eval 'location.pathname') -eq '/slow-opener' -and (Eval 'document.readyState') -eq 'interactive'} 'slow document committed'
    [void](Eval "window.open('$signIn&state=slow','_blank','popup');true" $true)
    Wait-For {@(Pages).Count -eq 2} 'sign-in popup during load'
    Check 'sign-in can open once the document commits while a resource is still loading' ((Eval 'document.readyState') -ne 'complete')
    Wait-For {Requested "$signIn&state=slow"} 'slow sign-in reached its destination'
    Close-SignIn "$base$signIn&state=slow"

    Open-Page "$base/once-opener"
    [void](Eval "window.open('$alternate/once-listed?before','_blank','popup');true" $true)
    Start-Sleep -Milliseconds 500
    Check 'a filter-listed popup stays blocked' ((One-Page) -and !(Requested '/once-listed?before'))
    [void](Eval "addEventListener('message',e=>{if(e.origin==='$alternate')window.clickResult=e.data});true")
    [void](Eval "window.open('$alternate/once-item?first','_blank','popup');true" $true)
    Wait-For {@(Pages | Where-Object url -eq "$alternate/once-item?first").Count -eq 1} 'clicked popup committed'
    Check 'a click opens a window without any site setting' (@(Pages).Count -eq 2)
    $clicked=Connect-Page (Pages | Where-Object url -eq "$alternate/once-item?first")
    try {
        [void](Cdp $clicked ([ref]$script:seq) Runtime.evaluate @{expression="window.opener.postMessage('click-ok','$base');true";returnByValue=$true})
        Wait-For {(Eval 'window.clickResult') -eq 'click-ok'} 'clicked popup callback'
    } finally {$clicked.Dispose()}
    Check 'a clicked window keeps its live cross-origin opener' $true
    [void](Eval "window.open('$alternate/once-item?second','_blank','popup');true" $true)
    Wait-For {@(Pages | Where-Object url -eq "$alternate/once-item?second").Count -eq 1} 'second clicked popup'
    Check 'the next click replaces the clicked window instead of being swallowed' (@(Pages).Count -eq 2)
    Close-SignIn "$alternate/once-item?second"

    $downloads=Join-Path $data downloads
    Open-Page "$base/once-opener"
    [void](Eval "window.open('/popup-file.txt','_blank');true" $true)
    Wait-For {(Test-Path (Join-Path $downloads popup-file.txt)) -and (One-Page)} 'download from a new window'
    Check 'a download opened in a new window completes and the empty window closes' ((Get-Content (Join-Path $downloads popup-file.txt) -Raw) -eq 'fixture file')
    Start-Sleep -Seconds 6
    [void](Eval "window.open('/popup-redirect','_blank');true" $true)
    Wait-For {(Test-Path (Join-Path $downloads redirect-file.txt)) -and (One-Page)} 'download through a redirect from a new window'
    Check 'a download that a new window reaches through a redirect completes and the empty window closes' ((Get-Content (Join-Path $downloads redirect-file.txt) -Raw) -eq 'fixture file')
    Start-Sleep -Seconds 6
    [void](Eval "window.open('/popup-redirect','_blank');true" $true)
    Start-Sleep -Seconds 3
    Check 'a second redirected download leaves no window behind' (One-Page)
    Start-Sleep -Seconds 6
    [void](Eval "window.open('$alternate/once-item?page','_blank','popup');true" $true)
    Wait-For {@(Pages | Where-Object url -eq "$alternate/once-item?page").Count -eq 1} 'popup with a page'
    $clicked=Connect-Page (Pages | Where-Object url -eq "$alternate/once-item?page")
    try {[void](Cdp $clicked ([ref]$script:seq) Runtime.evaluate @{expression="location.href='/later-file.txt';true";returnByValue=$true})} finally {$clicked.Dispose()}
    Wait-For {Test-Path (Join-Path $downloads later-file.txt)} 'download from a window showing a page'
    Check 'a download started inside an open window completes and the window stays' (@(Pages).Count -eq 2)
    Close-SignIn "$alternate/once-item?page"
    Start-Sleep -Seconds 6
    [void](Eval "window.open('/popup-tool.exe','_blank');true" $true)
    Wait-For {(Test-Path (Join-Path $downloads popup-tool.exe)) -and (One-Page)} 'program download from a new window'
    Check 'a program downloaded from a new window gets the same Keep or Delete question as in a tab' ((Get-Content (Join-Path $data native-savecheck.txt) -Raw) -match 'exe;asked=true')

    Open-Page "$base/opener"
    [void](Eval "{let w=window.open('about:blank','_blank','popup');setTimeout(()=>{if(w)w.location='$alternate/once-listed?blank'},150)};true" $true)
    Start-Sleep -Milliseconds 1500
    Check 'a blank window sent on to a filter-listed address is closed' (One-Page)
    Check 'a blank window sent on to a filter-listed address does not load it' (!(Requested '/once-listed?blank'))
    Start-Sleep -Seconds 6 # the previous click's transient activation (5 s in Chromium) has expired
    [void](Eval "setTimeout(()=>window.open('$signIn&state=auto','_blank'),50);true")
    Start-Sleep -Milliseconds 800
    Check 'a sign-in window without a click stays blocked' ((One-Page) -and !(Requested "$signIn&state=auto"))
    Open-Page "$base/opener"
    Click-Shield
    $shield=Snapshot
    Check 'the Shield toolbar opens Raijin Bolt without a popup switch' ($shield -match 'open=true;kind=shield' -and $shield -match 'toggle=Raijin Bolt is on;on=true;enabled=true' -and $shield -notmatch 'Allow pop-ups')
    $bounds=[regex]::Match($shield,'width=(\d+);height=(\d+);scale=([\d.]+)')
    $scale=[double]$bounds.Groups[3].Value
    Check 'the actual Shield panel uses compact dimensions' ($bounds.Success -and [Math]::Abs(([int]$bounds.Groups[1].Value/$scale)-318) -lt 1 -and [Math]::Abs(([int]$bounds.Groups[2].Value/$scale)-122) -lt 1) # the protection switch only
    Click-Shield
    Check 'clicking the Shield toolbar button again closes the site panel' ((Snapshot).StartsWith('open=false'))

    Click-Shield
    $shield=Snapshot
    $protection=[regex]::Match($shield,'(?m)^row=0;rect=([\d,]+)').Groups[1].Value -split ','
    Click-OwnedRect 'RaijinPopup' $protection
    Command state
    Check 'the Raijin Bolt switch turns blocking off' ((Get-Content (Join-Path $data native-state.txt) -Raw) -match ';paused=true;')
    Check 'the open panel switches to Raijin Bolt is off in place' ((Snapshot) -match 'toggle=Raijin Bolt is off;on=false;enabled=true')
    Command 'popup:close'
    Open-Page "$base/opener"
    Click-Shield
    $shield=Snapshot
    Check 'a reopened panel still shows Raijin Bolt is off' ($shield -match 'toggle=Raijin Bolt is off;on=false;enabled=true')
    Click-OwnedRect 'RaijinPopup' $protection
    Command state
    Check 'switching Raijin Bolt back on resumes blocking' ((Get-Content (Join-Path $data native-state.txt) -Raw) -match ';paused=false;')
    Command 'popup:close'
    Open-Page "$base/opener"

    Click-Until 35 35 {(Eval 'location.pathname') -eq '/player'} 'ordinary _blank link'
    Check 'trusted player link navigates the same tab while its listed ad popup is blocked' ((One-Page) -and (Requested '/player') -and !(Requested '/click-ad'))

    Open-Page "$base/opener"
    Wait-For { !(Eval 'navigator.userActivation.isActive') } 'prior user activation expires'
    [void](Eval "setTimeout(()=>window.open('/automatic-popup','_blank'),50);true")
    Start-Sleep -Milliseconds 500
    Check 'a window still requires a user gesture' ((One-Page) -and !(Requested '/automatic-popup'))
    [void](Eval "document.body.innerHTML='<iframe src=$alternate/frame></iframe>';true")
    Wait-For {Requested '/frame'} 'cross-origin frame'
    Wait-For {Owned-Frame "$alternate/frame"} 'cross-origin frame DevTools target'
    $frameSocket=Connect-Page (Owned-Frame "$alternate/frame")
    try {
        Wait-For {(Cdp $frameSocket ([ref]$script:seq) Runtime.evaluate @{expression='!!document.querySelector("button")';returnByValue=$true}).result.result.value} 'cross-origin frame button is loaded'
        $click=Cdp $frameSocket ([ref]$script:seq) Runtime.evaluate @{
            expression='document.querySelector("button").click(); true';userGesture=$true;returnByValue=$true
        }
        if($click.error -or $click.result.exceptionDetails){throw 'Cross-origin frame did not accept the activated button action.'}
    } finally {$frameSocket.Dispose()}
    Wait-For {Requested '/frame-clicked'} 'the cross-origin frame receives the click'
    Wait-For {Requested '/frame-popup'} 'the frame window'
    Check 'a click inside a cross-origin frame opens a window too' (@(Pages | Where-Object url -eq "$alternate/frame-popup").Count -eq 1)
    Close-SignIn "$alternate/frame-popup"

    Open-Page "$base/opener"
    [void](Eval "addEventListener('message',e=>{if(e.origin==='$alternate')window.popupResult=e.data});true")
    [void](Eval "const child=window.open('about:blank','_blank');if(child)child.location='$alternate/blank-redirect';true" $true)
    Wait-For {@(Pages | Where-Object url -eq "$alternate/blank-redirect").Count -eq 1} 'blank popup redirect'
    Command state
    $tabs=@(Get-Content (Join-Path $data native-state.txt) | Where-Object {$_ -match '^tab='})
    Check 'a blank popup redirects to a separate window without adding a browser tab' (@(Pages).Count -eq 2 -and @($tabs).Count -eq 1)
    $child=Connect-Page (Pages | Where-Object url -eq "$alternate/blank-redirect")
    try {
        $result=Cdp $child ([ref]$script:seq) Runtime.evaluate @{expression="window.opener.postMessage('popup-ok','$base');true";returnByValue=$true}
        if($result.error -or $result.result.exceptionDetails){throw 'Popup opener callback failed.'}
        Wait-For {(Eval 'window.popupResult') -eq 'popup-ok'} 'cross-origin opener callback'
        Check 'the popup delivers a cross-origin callback to its live opener' $true
        [void](Cdp $child ([ref]$script:seq) Runtime.evaluate @{expression='setTimeout(()=>window.close(),100);true'})
        Wait-For {One-Page} 'script closes popup'
        Check 'script close keeps the browser and original page alive' (!$p.HasExited -and (Eval 'location.pathname') -eq '/opener')
    } finally {$child.Dispose()}

    [void](Eval "document.cookie='popup_fixture=isolated; path=/; max-age=3600';window.open('/cookie-popup','_blank');true" $true)
    Wait-For {@(Pages | Where-Object url -eq "$base/cookie-popup").Count -eq 1} 'popup for the cookie check'
    $child=Connect-Page (Pages | Where-Object url -eq "$base/cookie-popup")
    try {
        $cookie=Cdp $child ([ref]$script:seq) Runtime.evaluate @{expression="document.cookie.includes('popup_fixture=isolated')";returnByValue=$true}
        Check 'the same-origin popup uses its opener profile cookies' ($cookie.result.result.value -eq $true)
    } finally {$child.Dispose()}

    $socket.Dispose();$socket=$null
    Stop-NativeFixture $p $data
    $p=$null
    $p=Start-Owned (!$InPrivate)
    $socket=Connect-Owned
    Open-Page "$base/opener"
    Check 'the opposite browsing mode cannot see the opener profile cookie' (!(Eval "document.cookie.includes('popup_fixture=isolated')"))
} catch {$failure=$_.Exception.Message;throw} finally {
    if($socket){$socket.Dispose()}
    if($p){Stop-NativeFixture $p $data}
    Stop-Job $server -ErrorAction SilentlyContinue
    Remove-Job $server -Force -ErrorAction SilentlyContinue
    @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;inPrivate=[bool]$InPrivate;failure=$failure;checks=$checks.ToArray();scope='Disposable native profile, loopback WebView2, CDP pointer events and native Shield commands.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
