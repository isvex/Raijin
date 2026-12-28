[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$NativePrompt,[switch]$HttpBlocked)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
foreach($scheme in 'stremio','spotify','ms-settings'){
    if(!(Test-Path -LiteralPath "Registry::HKEY_CLASSES_ROOT\$scheme")){throw "This test requires a registered $scheme protocol."}
}
$fixtureRoot=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-external-apps-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($fixtureRoot)
function Free-Port{$listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);try{$listener.Start();$listener.LocalEndpoint.Port}finally{$listener.Stop()}}
$port=Free-Port
$fixturePage="http://127.0.0.1:$port/"
$server=Start-Job -ArgumentList $port,$fixtureRoot -ScriptBlock {
    param($port,$fixtureRoot)
    $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port)
    $html=@"
<!doctype html><title>Owned app-link fixture</title>
<script>addEventListener('message',e=>{if(e.data==='fixture-foreign-click') window.foreignClickObserved=true;});</script>
<p><a id="direct" href="stremio:///detail/movie/tt1234567/tt1234567">Stremio</a></p>
<p><a id="blank" href="stremio:///detail/movie/tt1234567/tt1234567" target="_blank">Stremio in new tab</a></p>
<p><a id="generic" href="ms-settings:about">Windows Settings</a></p>
<p><a id="spotify" href="spotify:track:6rqhFgbbKwnb9MLmUQDhG6">Spotify track</a></p>
<p><a id="unknown" href="raijin-fixture-unregistered-xb3q:example">Unregistered protocol</a></p>
<iframe id="foreign" title="Cross-origin app-link fixture" src="http://localhost:$port/foreign"></iframe>
"@
    $frameHtml=@'
<!doctype html><title>Foreign fixture</title>
<a href="ms-settings:about" onclick="if(event.isTrusted) parent.postMessage('fixture-foreign-click','*')">Cross-origin app link</a>
'@
    $listener.Start()
    [IO.File]::WriteAllText((Join-Path $fixtureRoot ready),'ready')
    try{while($true){
        if(!$listener.Pending()){Start-Sleep -Milliseconds 15;continue}
        $client=$listener.AcceptTcpClient();$client.ReceiveTimeout=1000
        try{
            $stream=$client.GetStream();$stream.ReadTimeout=1000
            $reader=[IO.StreamReader]::new($stream)
            $request=$reader.ReadLine();while($reader.ReadLine()){}
            $body=[Text.Encoding]::UTF8.GetBytes($(if($request -match ' /foreign '){$frameHtml}else{$html}))
            $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
            $stream.Write($header,0,$header.Length);$stream.Write($body,0,$body.Length)
        }catch{}finally{$client.Dispose()}
    }}finally{$listener.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$socket=$null;$old=$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Events{Get-Content (Join-Path $script:profile security-checks.txt) -Raw}
function Eligible{[regex]::Matches((Events),'external-scheme-eligible=true').Count}
function Canceled{[regex]::Matches((Events),'external-scheme-cancel=true').Count}
function Evaluate($expression){
    $reply=Cdp $script:socket ([ref]$script:messageId) Runtime.evaluate @{expression=$expression;returnByValue=$true;userGesture=$false}
    if($reply.error -or $reply.result.exceptionDetails){throw 'Owned page evaluation failed.'}
    $reply.result.result.value
}
function Launch($private){
    $script:profile=Join-Path $fixtureRoot $(if($private){'private'}else{'normal'})
    [void][IO.Directory]::CreateDirectory($script:profile)
    $debug=Free-Port
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$debug"
    $args=@('--data-dir',('"'+$script:profile+'"'),'--test-open-file','--test-eager-home','--test-fault=app-link-review')
    if($NativePrompt){$args+='--test-fault=app-link-native-prompt'}
    if($private){$args+='--inprivate'}
    try{$script:p=Start-Process $NativeExe -ArgumentList $args -PassThru}finally{$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old}
    $target=$null
    for($i=0;$i -lt 80 -and !$target;$i++){
        try{$target=(Invoke-RestMethod "http://127.0.0.1:$debug/json" -TimeoutSec 2) | Where-Object type -eq page | Select-Object -First 1}catch{}
        if(!$target){Start-Sleep -Milliseconds 200}
    }
    if(!$target){throw 'Owned WebView target unavailable.'}
    $script:socket=[Net.WebSockets.ClientWebSocket]::new()
    [void]$script:socket.ConnectAsync([Uri]$target.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $script:messageId=0
    Send-NativeCommand $script:p $script:profile "navigate-active:$fixturePage"
    for($i=0;$i -lt 70;$i++){
        if((Evaluate "document.readyState === 'complete' && document.title === 'Owned app-link fixture'")){return}
        Start-Sleep -Milliseconds 120
    }
    throw 'Owned test document did not load.'
}
function Stop-Owned{if($script:socket){$script:socket.Dispose();$script:socket=$null};if($script:p){Stop-NativeFixture $script:p $script:profile;$script:p=$null}}
function Click-Link($id){
    $position=if($id -eq 'foreign'){'r.left+35,r.top+18'}else{'r.x+r.width/2,r.y+r.height/2'}
    $point=(Evaluate "JSON.stringify((r=>[$position])(document.getElementById('$id').getBoundingClientRect()))") | ConvertFrom-Json
    foreach($event in 'mousePressed','mouseReleased'){
        $r=Cdp $script:socket ([ref]$script:messageId) Input.dispatchMouseEvent @{type=$event;x=$point[0];y=$point[1];button='left';clickCount=1}
        if($r.error){throw 'Owned link click failed.'}
    }
}
function Wait-ForCount($previous,[scriptblock]$read){
    for($i=0;$i -lt 35 -and (& $read) -eq $previous;$i++){Start-Sleep -Milliseconds 100}
}
function Verify-NativePrompt{
    Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
    Start-Sleep -Milliseconds 500
    Click-Link direct
    Wait-ForCount 0 {Eligible}
    Check 'Stremio click reaches WebView2 without host cancellation' ((Eligible) -eq 1 -and (Canceled) -eq 0) "eligible=$(Eligible); canceled=$(Canceled)"
    $p.Refresh()
    if($p.MainWindowHandle -eq [IntPtr]::Zero){throw 'Owned browser window unavailable.'}
    $window=[Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
    if($window.Current.ProcessId -ne $p.Id){throw 'Refusing to inspect a window outside the fixture.'}
    $descendants=[Windows.Automation.TreeScope]::Descendants
    $all=[Windows.Automation.Condition]::TrueCondition
    $originText=$fixturePage.TrimEnd('/')
    $labels=@()
    for($i=0;$i -lt 12;$i++){
        $elements=$window.FindAll($descendants,$all)
        $labels=@($elements | ForEach-Object {$_.Current.Name})
        if($labels -match '^This site is trying to open '){break}
        Start-Sleep -Milliseconds 250
    }
    Check 'WebView2 displays its installed-app confirmation' ([bool]($labels -match '^This site is trying to open ') -and 'Open' -in $labels -and 'Cancel' -in $labels) 'built-in title, Open and Cancel'
    Check 'WebView2 shows the site and its Always allow option' ("$originText wants to open this application." -in $labels -and [bool]($labels -match ('^Always allow '+[regex]::Escape($originText)))) 'site attribution and remembered choice'
}
function Verify-BlockedLinks($label){
    foreach($id in 'direct','blank','generic'){
        $canceled=Canceled
        Click-Link $id
        Wait-ForCount $canceled {Canceled}
        Check "$label blocks the $id link" ((Eligible) -eq 0 -and (Canceled) -gt $canceled -and (Evaluate 'location.href') -eq $fixturePage) 'no delegation'
    }
}
try{
    for($i=0;$i -lt 50 -and !(Test-Path (Join-Path $fixtureRoot ready));$i++){Start-Sleep -Milliseconds 100}
    Launch $false
    if($NativePrompt){Verify-NativePrompt;return}
    if($HttpBlocked){Start-Sleep -Milliseconds 500;Verify-BlockedLinks 'Production HTTP';return}
    for($i=0;$i -lt 48 -and (Evaluate 'navigator.userActivation.isActive');$i++){Start-Sleep -Milliseconds 200}
    Check 'Script case begins without renderer activation' (!(Evaluate 'navigator.userActivation.isActive')) 'inactive document'
    [void](Evaluate "setTimeout(() => document.getElementById('direct').click(), 50); true")
    Wait-ForCount 0 {Canceled}
    Check 'Script activation is not eligible' ((Eligible) -eq 0) "canceled=$(Canceled)"
    Click-Link foreign
    for($i=0;$i -lt 20 -and !(Evaluate 'window.foreignClickObserved === true');$i++){Start-Sleep -Milliseconds 100}
    Check 'The cross-origin frame receives the trusted link click' (Evaluate 'window.foreignClickObserved === true') 'fixture message'
    Start-Sleep -Milliseconds 600
    Check 'Cross-origin frame click is blocked' ((Eligible) -eq 0) 'registered protocol, different origin'
    $expected=0
    foreach($id in 'direct','blank','generic','spotify'){
        Click-Link $id
        Wait-ForCount $expected {Eligible}
        $expected++
        Check "$id reaches the WebView2 handoff decision once" ((Eligible) -eq $expected) "eligible=$(Eligible)"
        Check "$id keeps the source document" ((Evaluate 'location.href') -eq $fixturePage) 'same page after cancel'
    }
    Click-Link unknown
    Start-Sleep -Milliseconds 700
    Check 'Unregistered protocol does not become eligible' ((Eligible) -eq $expected -and (Evaluate 'location.href') -eq $fixturePage) 'no handler'
    Stop-Owned
    Launch $true
    Verify-BlockedLinks 'InPrivate'
}catch{$failure=$_.Exception.Message;throw}finally{
    Stop-Owned
    Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
    @{nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope=$(if($NativePrompt){'Owned loopback profile and WebView2 prompt. The fixture closes without accepting the prompt.'}elseif($HttpBlocked){'Normal executable, owned HTTP loopback page, user clicks to registered app links.'}else{'Owned loopback profiles and renderer clicks. The fault-only recorder cancels before WebView2 prompts or dispatches.'})}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks | ForEach-Object {[pscustomobject]$_} | Format-Table name,success
