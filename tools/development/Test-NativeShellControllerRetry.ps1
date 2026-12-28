[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output, [switch]$ProcessFailures)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/rc-controller-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$requests = Join-Path $root requests.txt
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = $listener.LocalEndpoint.Port
$listener.Stop()
$server = Start-Job -ArgumentList $port,$requests -ScriptBlock {
    param($port, $requests)
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port)
    $listener.Start()
    try {
        while ($true) {
            if (!$listener.Pending()) {
                Start-Sleep -Milliseconds 20
                continue
            }
            $client = $listener.AcceptTcpClient();$client.ReceiveTimeout=1000
            try {
                $stream = $client.GetStream()
                $stream.ReadTimeout = 2000
                $reader = [IO.StreamReader]::new($stream)
                $line = $reader.ReadLine()
                while ($reader.ReadLine()) {}
                if ($line -notmatch '^GET (/[-a-z]+) HTTP/') { continue }
                $path = $Matches[1]
                for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($requests,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(($path)+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}}
                $body = [Text.Encoding]::UTF8.GetBytes("<title>RC fixture $path</title><h1>OK</h1>")
                $head = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n")
                $stream.Write($head, 0, $head.Length)
                $stream.Write($body, 0, $body.Length)
            } catch {} finally { $client.Dispose() }
        }
    } finally { $listener.Stop() }
}

function Await-Title($process, [string]$text) {
    for ($i = 0; $i -lt 100; $i++) {
        $process.Refresh()
        if ($process.HasExited) { throw 'Owned browser exited.' }
        if ($process.MainWindowTitle.Contains($text)) { return }
        Start-Sleep -Milliseconds 150
    }
    throw "Owned window did not display: $text"
}

function Launch-Owned($data) {
    $process = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
    if ((Wait-Window $process 20) -eq [IntPtr]::Zero) {
        Stop-NativeFixture $process $data
        throw 'Owned HWND not found.'
    }
    $process
}

function Read-Tabs($process, $data) {
    Send-NativeCommand $process $data 'state'
    Get-Content -LiteralPath (Join-Path $data native-state.txt) | Where-Object { $_ -match '^tab=' }
}

function Count-Requests([string]$path) {
    @(Get-Content -LiteralPath $requests | Where-Object { $_ -eq $path }).Count
}

$checks = [Collections.Generic.List[object]]::new()
$failure = $null
try {
    foreach ($fault in 'immediate', 'completion', 'null-core', 'downloads', 'downloads-private') {
        $data = Join-Path $root $fault
        $injected = $fault -replace '-private$',''
        [void][IO.Directory]::CreateDirectory($data)
        $arguments = @('--data-dir', ('"' + $data + '"'), '--test-open-file')
        if ($fault -eq 'null-core' -or $fault -eq 'downloads-private') { $arguments += '--inprivate' }
        $process = Start-Process -FilePath $NativeExe -ArgumentList $arguments -PassThru
        try {
            if ((Wait-Window $process 20) -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }
            Send-NativeCommand $process $data "controller-fault:$injected`nnavigate-active:http://127.0.0.1:$port/$fault"
            Await-Title $process 'could not open securely'
            if (Test-Path -LiteralPath $requests) {
                if ((Get-Content -LiteralPath $requests) -contains "/$fault") { throw 'Failed controller started navigation.' }
            }
            Send-NativeCommand $process $data 'controller-retry'
            Await-Title $process "RC fixture /$fault"
            $tabs = @(Read-Tabs $process $data)
            if ($tabs.Count -ne 1 -or $tabs[0] -notmatch 'id=1;') { throw 'Retry changed the logical tab.' }
            if ($injected -eq 'downloads') {
                # The registration failure is recorded and the retry (no fault left) registers normally.
                $security = Get-Content -LiteralPath (Join-Path $data security-checks.txt)
                if ($security -notcontains 'downloads-attached=false' -or $security -notcontains 'downloads-attached=true') { throw 'Download registration failure and its successful retry were not both recorded.' }
            }
            $checks.Add([ordered]@{ name="controller fault $fault"; success=$true; fault=$fault; private=($fault -eq 'null-core' -or $fault -eq 'downloads-private'); outcome='failure visible, no early request, same tab navigated on explicit retry' })
        } finally { Stop-NativeFixture $process $data }
    }
    if ($ProcessFailures) {
        # Inject classifications through the same host handler using real controllers.
        # No process is deliberately crashed or terminated by these cases.
        $data = Join-Path $root 'process-failure'
        [void][IO.Directory]::CreateDirectory($data)
        $process = Launch-Owned $data
        try {
            $base = "http://127.0.0.1:$port"
            Send-NativeCommand $process $data "navigate-active:$base/first"
            Await-Title $process 'RC fixture /first'
            [IO.File]::WriteAllText((Join-Path $data open.txt), "$base/second")
            Await-Title $process 'RC fixture /second'
            Send-NativeCommand $process $data "fixture-process-failed:4`nfixture-process-failed:6"
            Start-Sleep -Milliseconds 500
            Await-Title $process 'RC fixture /second'
            $checks.Add(@{ name='utility and GPU'; success=$true; fault='utility and GPU'; outcome='runtime-managed failures left the loaded page and title intact' })

            Send-NativeCommand $process $data 'fixture-process-failed:3'
            Await-Title $process 'embedded frame stopped'
            Send-NativeCommand $process $data "fixture-process-failed:2`nfixture-process-failed:2"
            Await-Title $process 'page stopped responding'
            $checks.Add(@{ name='frame and unresponsive renderer'; success=$true; fault='frame and unresponsive renderer'; outcome='actionable notices and no automatic reload' })

            Send-NativeCommand $process $data "fixture-process-failed:1`nfixture-process-failed:3"
            Await-Title $process 'page crashed'
            $before = Count-Requests '/second'
            Send-NativeCommand $process $data 'controller-retry'
            Await-Title $process 'RC fixture /second'
            for ($i=0; $i -lt 60 -and (Count-Requests '/second') -eq $before; $i++) { Start-Sleep -Milliseconds 100 }
            if ((Count-Requests '/second') -le $before -or @(Read-Tabs $process $data).Count -ne 2) {
                throw 'Renderer recovery did not reload the page or changed logical tabs.'
            }
            $checks.Add(@{ name='renderer'; success=$true; fault='renderer'; outcome='explicit reload retained both logical tabs' })

            Send-NativeCommand $process $data "fixture-process-failed:0`nfixture-process-failed:0"
            Await-Title $process 'browser engine stopped'
            Send-NativeCommand $process $data "controller-retry`nnavigate-active:$base/forbidden"
            Start-Sleep -Milliseconds 500
            Await-Title $process 'browser engine stopped'
            if ((Get-Content -LiteralPath $requests) -contains '/forbidden' -or @(Read-Tabs $process $data).Count -ne 2) {
                throw 'Engine failure opened a new controller or lost logical tabs.'
            }
            $checks.Add(@{ name='browser'; success=$true; fault='browser'; outcome='duplicate signal coalesced, no implicit restart, both tabs retained' })
            Send-NativeCommand $process $data 'exit'
            if (!$process.WaitForExit(10000) -or $process.ExitCode -ne 0) { throw 'Owned browser did not exit normally.' }
        } finally { Stop-NativeFixture $process $data }

        $process = Launch-Owned $data
        try {
            Await-Title $process 'RC fixture /second'
            $tabs = @(Read-Tabs $process $data)
            if ($tabs.Count -ne 2 -or $tabs[0] -notmatch 'deferred=true;') { throw 'Owned relaunch did not restore both tabs lazily.' }
            Send-NativeCommand $process $data 'select:0'
            Await-Title $process 'RC fixture /first'
            $checks.Add(@{ name='browser relaunch'; success=$true; fault='browser relaunch'; outcome='clean new process restored both tabs and loaded a deferred tab on selection' })
        } finally { Stop-NativeFixture $process $data }
    }
} catch {
    $failure = $_.Exception.Message
    throw
} finally {
    Stop-Job $server -ErrorAction SilentlyContinue
    Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256=(Get-FileHash -LiteralPath $NativeExe).Hash; checks=$checks.ToArray(); failure=$failure; scope='Owned loopback server and HWNDs. Failure signals are injected and use live WebView2 controllers. No runtime process is deliberately crashed.' } |
        ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
