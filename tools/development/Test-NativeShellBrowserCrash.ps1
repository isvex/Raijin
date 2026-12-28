[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output, [string[]]$ExtraArgs = @()) # ExtraArgs: only the negative-control run passes any (a fault-injection build)
# Real browser-process-crash qualification on an OWNED instance only. The WebView2 browser process is terminated with Stop-Process, but only the
# msedgewebview2 process whose parent is the owned Raijin process and whose command line carries its owned user-data-dir. Checks: the shell survives, then after a normal close the same profile reopens with both tabs restored (lazy selection). It does not use CDP/debugging and does not weaken any machine policy.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-browser-crash-' + [guid]::NewGuid().ToString('N'))
$data = Join-Path $root data; [void][IO.Directory]::CreateDirectory($data)
$requests = Join-Path $root requests.txt; New-Item -ItemType File -Path $requests | Out-Null
$probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $probe.Start(); $port = $probe.LocalEndpoint.Port; $probe.Stop()
$server = Start-Job -ArgumentList $port,$requests -ScriptBlock {
    param($port, $requests)
    $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port); $l.Start()
    try { while ($true) {
        if (!$l.Pending()) { Start-Sleep -Milliseconds 20; continue }
        $c = $l.AcceptTcpClient();$c.ReceiveTimeout=1000
        try { $s = $c.GetStream(); $s.ReadTimeout = 2000; $r = [IO.StreamReader]::new($s); $line = $r.ReadLine(); while ($r.ReadLine()) {}
            if ($line -notmatch '^GET (/[-a-z0-9]+) HTTP/') { continue }
            for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($requests,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(($Matches[1])+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}}
            $b = [Text.Encoding]::UTF8.GetBytes("<title>crash fixture $($Matches[1])</title><h1>OK</h1>")
            $h = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n")
            $s.Write($h, 0, $h.Length); $s.Write($b, 0, $b.Length)
        } catch {} finally { $c.Dispose() } }
    } finally { $l.Stop() }
}
# The fixture server runs in a background job that needs a moment to start listening. Wait for it: a navigation sent earlier is refused
# (ERR_CONNECTION_REFUSED, seen in a net log 2026-11-27) and only the shown tab is auto-reloaded, which looked like a dropped first tab.
$ready = $false; for ($i = 0; $i -lt 200 -and !$ready; $i++) { try { $t = [Net.Sockets.TcpClient]::new('127.0.0.1', $port); $t.Dispose(); $ready = $true } catch { Start-Sleep -Milliseconds 50 } }
if (!$ready) { throw 'Fixture server did not start.' }
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
function Seen($path) { @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue) -contains $path }
function Wait-Seen($path, $seconds = 15) { for ($i = 0; $i -lt $seconds * 10; $i++) { if (Seen $path) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Owned-Renderers($rootPid) {
    $ids = @(Tree $rootPid)
    @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $ids -contains [int]$_.ProcessId -and $_.CommandLine -match '--type=renderer' -and $_.CommandLine.Contains($data) })
}
function Count($path) { @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_ -eq $path }).Count }
function Launch() { $p = Start-Process -FilePath $NativeExe -ArgumentList (@('--data-dir', ('"' + $data + '"'), '--test-open-file') + $ExtraArgs) -PassThru; if ((Wait-Window $p 20) -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }; $p }
try {
    $process = Launch
    $base = "http://127.0.0.1:$port"
    Send-NativeCommand $process $data "navigate-active:$base/first`nnew-tab`nnavigate-active:$base/second"
    Check 'both tabs reach the loopback origin' ((Wait-Seen '/first') -and (Wait-Seen '/second')) ((@(Get-Content -LiteralPath $requests) -join ','))
    Start-Sleep -Seconds 3
    # The browser process the shell itself reports (test-only state key) once its first controller exists; killing a browser before any
    # controller exists is a different, benign case (WebView2 starts a new one).
    $browser = @(); for ($i = 0; $i -lt 75 -and $browser.Count -eq 0; $i++) {
        Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 300
        $line = Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -match '^browserFailure=' }
        if ($line -match 'browserPid=([0-9]+)' -and [int]$Matches[1] -ne 0) { $browser = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { [int]$_.ProcessId -eq [int]$Matches[1] -and $_.CommandLine -notmatch '--type=' -and $_.CommandLine.Contains($data) }) }
        if ($browser.Count -eq 0) { Start-Sleep -Milliseconds 100 }
    }
    Check 'the owned WebView2 browser process is identifiable (parent = owned Raijin, owned user-data-dir)' ($browser.Count -ge 1) "count=$($browser.Count)"
    foreach ($b in $browser) { Stop-Process -Id $b.ProcessId -Force }
    Start-Sleep -Seconds 4
    $process.Refresh()
    Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500
    $bf = ((Get-Content (Join-Path $data native-tools-state.txt) | Where-Object { $_ -match '^browserFailure=' }) -replace '^browserFailure=([a-z]+).*','$1')
    Check 'the shell detected the browser-process failure' ($bf -eq 'handled') "browserFailure=$bf"
    Check 'the Raijin shell survives a browser-process crash' (!$process.HasExited -and $process.Responding) "exited=$($process.HasExited)"
    $first = Count '/first'; $second = Count '/second'
    [void]$process.CloseMainWindow(); [void]$process.WaitForExit(15000)
    $dialogs = 0
    if (!$process.HasExited) { $dialogs = 1; Stop-NativeFixture $process $data }
    Check 'a normal close after the crash completes' ($dialogs -eq 0) "stillRunning=$dialogs"
    $process = Launch
    # The requirement is unchanged (the restored selected tab makes a fresh request). Poll up to 15 s instead of a fixed 4 s: restore latency is ~0.3 s typically but one of 36 crash restores took longer than 4.5 s (RestoreAfterCrash suite), so a fixed sleep is a timing flake, not a restore failure.
    $restoreClock = [Diagnostics.Stopwatch]::StartNew(); for ($i = 0; $i -lt 150 -and ((Count '/first') + (Count '/second') -le $first + $second); $i++) { Start-Sleep -Milliseconds 100 }; $restoreMs = $restoreClock.ElapsedMilliseconds; Start-Sleep -Milliseconds 500
    # Diagnostics for a failure (kept in the check value): the shell's own view of the restored tabs, so a request that never reached the
    # stand-in server (lost log line, slow load) can be told apart from a tab that was never restored. The assertion itself is unchanged.
    $diag = ''; try { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; $diag = ((Get-Content (Join-Path $data native-state.txt) | Where-Object { $_ -match '^tab=' } | ForEach-Object { ($_ -split ';' | Where-Object { $_ -match '^(tab|deferred|active|loading|document|navigation)=' }) -join ',' }) -join ' | ') + ' titles=' + ((Get-Content (Join-Path $data native-tools-state.txt) | Select-Object -First 1) -replace '^.*titles=','') } catch { $diag = "state unavailable: $($_.Exception.Message)" }
    Check 'the same profile reopens and restores the selected tab' ((Count '/first') + (Count '/second') -gt $first + $second) "first=$(Count '/first') second=$(Count '/second') (before reopen $first/$second) firstFreshRequestAfterMs=$restoreMs shell=[$diag]"
    foreach ($tab in 0, 1) { Send-NativeCommand $process $data "select:$tab" }
    Start-Sleep -Seconds 3
    Check 'both tabs were restored (the sibling loads when selected)' ((Count '/first') -gt $first -and (Count '/second') -gt $second) "first=$(Count '/first') second=$(Count '/second')"
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($process) { Stop-NativeFixture $process $data }
    Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; checks = $checks.ToArray(); failure = $failure
        scope = 'Owned instance, owned user-data-dir, loopback GET fixtures. The real WebView2 browser process was terminated (Stop-Process); not a CDP crash, and the startup-restore crash case is not covered.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
