[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# Crash during startup session restoration, on OWNED instances only (owned user-data-dir, loopback fixtures). Real WebView2
# processes are terminated with Stop-Process, restricted to the owned tree / owned user-data-dir. Cases:
#  A. browser-process failure while the restored session is open: shell survives, original session is preserved, the next
#     launch opens fresh, archives the original once, and does not keep the restore marker (no restart loop).
#  B. repeated failure: the fresh window's own browser crash does not re-archive or block the following launch.
#  C. renderer failure during restore: the session is still saved normally and restored on the next launch.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-restore-crash-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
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
            $b = [Text.Encoding]::UTF8.GetBytes("<title>restore fixture $($Matches[1])</title><h1>OK</h1>")
            $h = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n")
            $s.Write($h, 0, $h.Length); $s.Write($b, 0, $b.Length)
        } catch {} finally { $c.Dispose() } }
    } finally { $l.Stop() }
}
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null; $data = $null
$base = "http://127.0.0.1:$port"
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
function Count($path) { @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_ -eq $path }).Count }
function Wait-Count($path, $above, $seconds = 15) { for ($i = 0; $i -lt $seconds * 10; $i++) { if ((Count $path) -gt $above) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function New-Profile($count) {
    $d = Join-Path $root ([guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($d)
    $rows = (0..($count - 1) | ForEach-Object { "tab`t0`t$base/t$_`tTab $_" }) -join "`n"
    [IO.File]::WriteAllText((Join-Path $d native-session.v1), "RaijinNativeSession=1`nactive`t0`n$rows`n"); $d
}
function Launch() { $p = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru; if ((Wait-Window $p 20) -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }; $p }
function Tabs() { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; @(Get-Content (Join-Path $data native-state.txt) | Where-Object { $_ -match '^tab=' }).Count }
function Owned-Browser() { @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { [int]$_.ParentProcessId -eq $process.Id -and $_.CommandLine -notmatch '--type=' -and $_.CommandLine.Contains($data) }) }
function App-Browser() {
    # The WebView2 browser process the shell itself reports (test-only state key) once its first controller exists.
    for ($i = 0; $i -lt 75; $i++) {
        Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 300
        $line = Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -match '^browserFailure=' }
        if ($line -match 'browserPid=([0-9]+)' -and [int]$Matches[1] -ne 0) {
            $found = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { [int]$_.ProcessId -eq [int]$Matches[1] -and $_.CommandLine -notmatch '--type=' -and $_.CommandLine.Contains($data) })
            if ($found.Count -eq 1) { return $found }
        }
        Start-Sleep -Milliseconds 100
    }
    @()
}
function Browser-Failure() { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; ((Get-Content (Join-Path $data native-tools-state.txt) | Where-Object { $_ -match '^browserFailure=' }) -replace '^browserFailure=([a-z]+).*','$1') }
function Owned-Renderers() { $ids = @(Tree $process.Id); @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $ids -contains [int]$_.ProcessId -and $_.CommandLine -match '--type=renderer' -and $_.CommandLine.Contains($data) }) }
function Close-Window() { [void]$process.CloseMainWindow(); [void]$process.WaitForExit(15000); if (!$process.HasExited) { Stop-NativeFixture $process $data; return $false }; $true }
function Archives() { @(Get-ChildItem -LiteralPath $data -Filter 'native-session-recovered-*.v1') }
$marker = { Join-Path $data native-session-restoring }
try {
    # A. Browser-process failure while the restored session is open.
    $data = New-Profile 3; $original = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
    $before = Count '/t0'
    $process = Launch
    Check 'A: the restored selected tab loads' (Wait-Count '/t0' $before) "t0=$(Count '/t0')"
    Check 'A: restore marker exists while restoring' (Test-Path (& $marker)) 'marker present'
    $b = @(App-Browser)
    Check 'A: the owned browser process is identifiable' ($b.Count -ge 1) "count=$($b.Count)"
    foreach ($x in $b) { Stop-Process -Id $x.ProcessId -Force }
    Start-Sleep -Seconds 4; $process.Refresh()
    Check 'A: the shell reports the browser failure' ((Browser-Failure) -eq 'handled') (Browser-Failure)
    Check 'A: the shell survives a browser failure during restore' (!$process.HasExited -and $process.Responding) "exited=$($process.HasExited)"
    Check 'A: closing after the failure completes' (Close-Window) 'closed'
    Check 'A: the original session is preserved byte for byte' ([IO.File]::ReadAllText((Join-Path $data native-session.v1)) -ceq $original) 'session unchanged'
    Check 'A: the restore marker is kept for the next launch' (Test-Path (& $marker)) 'marker present after failed restore'
    $process = Launch; Start-Sleep -Seconds 2
    Check 'A: next launch starts (no restart loop) with one fresh tab' ((Tabs) -eq 1) 'fresh tab'
    Check 'A: the original is archived once and the marker cleared' ((Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $original -and !(Test-Path (& $marker))) "archives=$((Archives).Count)"
    # B. Repeated failure: the fresh window crashes too.
    $loaded = $false; for ($try = 0; $try -lt 3 -and !$loaded; $try++) { Send-NativeCommand $process $data "navigate-active:$base/fresh"; $loaded = Wait-Count '/fresh' 0 10 }
    Check 'B: the fresh window loads a page' $loaded "requests=$(Count '/fresh')"
    $b = @(App-Browser); foreach ($x in $b) { Stop-Process -Id $x.ProcessId -Force }
    Start-Sleep -Seconds 4; $process.Refresh()
    Check 'B: the shell reports the second browser failure' ((Browser-Failure) -eq 'handled') (Browser-Failure)
    Check 'B: the shell survives a second browser failure' (!$process.HasExited) "exited=$($process.HasExited)"
    Check 'B: closing completes' (Close-Window) 'closed'
    Check 'B: the archive is intact and not duplicated' ((Archives).Count -eq 1 -and [IO.File]::ReadAllText((Archives)[0].FullName) -ceq $original) "archives=$((Archives).Count)"
    $process = Launch; Start-Sleep -Seconds 2
    Check 'B: a third launch still starts normally and creates no new archive' ((Tabs) -ge 1 -and (Archives).Count -eq 1) "archives=$((Archives).Count)"
    Check 'B: that launch closes cleanly and leaves no restore marker' ((Close-Window) -and !(Test-Path (& $marker))) 'closed, marker cleared'
    # C. Renderer failure while the restored session is open.
    $data = New-Profile 3; $before = Count '/t0'
    $process = Launch
    Check 'C: the restored selected tab loads' (Wait-Count '/t0' $before) "t0=$(Count '/t0')"
    Start-Sleep -Seconds 2
    $r = @(Owned-Renderers)
    Check 'C: an owned renderer is identifiable' ($r.Count -ge 1) "count=$($r.Count)"
    Stop-Process -Id ($r | Select-Object -First 1).ProcessId -Force
    Start-Sleep -Seconds 3; $process.Refresh()
    Check 'C: the shell survives a renderer failure during restore' (!$process.HasExited -and $process.Responding) "exited=$($process.HasExited)"
    Check 'C: closing completes' (Close-Window) 'closed'
    $saved = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
    Check 'C: the session is still saved with all three tabs' (([regex]::Matches($saved, "(?m)^tab`t")).Count -eq 3) (($saved -split "`n" | Select-Object -First 1))
    Check 'C: no marker and no archive remain' (!(Test-Path (& $marker)) -and (Archives).Count -eq 0) 'clean'
    $process = Launch; Start-Sleep -Seconds 2
    Check 'C: the next launch restores the three tabs' ((Tabs) -eq 3) 'restored'
    Check 'C: that launch closes cleanly' (Close-Window) 'closed'
    # D. The archive written after an interrupted restore is a valid session snapshot (loads as 3 tabs when used as the session).
    $data = New-Profile 3; $original = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
    $process = Launch; [void](Wait-Count '/t0' 0); Start-Sleep -Seconds 2
    for ($i = 0; $i -lt 50 -and @(Owned-Browser).Count -eq 0; $i++) { Start-Sleep -Milliseconds 200 }
    $b = @(App-Browser); Check 'D: the owned browser process is identifiable before it is terminated' ($b.Count -ge 1) "count=$($b.Count)"
    foreach ($x in $b) { Stop-Process -Id $x.ProcessId -Force }; Start-Sleep -Seconds 4
    Check 'D: the shell reports the browser failure' ((Browser-Failure) -eq 'handled') (Browser-Failure)
    [void](Close-Window); $process = Launch; Start-Sleep -Seconds 2; [void](Close-Window)
    $archive = @(Archives); Check 'D: an archive exists after the interrupted restore' ($archive.Count -eq 1) "archives=$($archive.Count)"
    $probeData = Join-Path $root ([guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($probeData)
    Copy-Item -LiteralPath $archive[0].FullName -Destination (Join-Path $probeData native-session.v1)
    $keep = $data; $data = $probeData; $process = Launch; Start-Sleep -Seconds 2
    Check 'D: the archive loads as a valid session (3 tabs) when placed as the session file' ((Tabs) -eq 3) 'restored from archive'
    [void](Close-Window); $data = $keep
    # E. Process killed at several points of startup, including before the first window: the session is never lost and the next launch works.
    foreach ($delay in 20, 60, 120, 250, 500, 1000) {
        $data = New-Profile 3; $original = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
        $p = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
        Start-Sleep -Milliseconds $delay
        foreach ($id in @(Tree $p.Id | Sort-Object -Descending)) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
        [void]$p.WaitForExit(10000); Start-Sleep -Milliseconds 800
        $process = Launch; Start-Sleep -Seconds 2
        $alive = !$process.HasExited -and $process.Responding
        [void](Close-Window)
        $arch = @(Archives); $sess = [IO.File]::ReadAllText((Join-Path $data native-session.v1))
        $kept = ($arch.Count -eq 1 -and [IO.File]::ReadAllText($arch[0].FullName) -ceq $original) -or ([regex]::Matches($sess, "(?m)^tab`t")).Count -eq 3
        Check "E: killed ${delay} ms after launch - the next launch starts, closes cleanly and the 3 tabs are kept (archive=$($arch.Count))" ($alive -and $kept -and !(Test-Path (& $marker))) "alive=$alive kept=$kept marker=$(Test-Path (& $marker))"
    }
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($process -and !$process.HasExited) { Stop-NativeFixture $process $data }
    Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; checks = $checks.ToArray(); failure = $failure
        scope = 'Owned instances, owned user-data-dirs, loopback fixtures. Real WebView2 browser/renderer processes terminated with Stop-Process while a seeded 3-tab session was restoring. Not CDP Page.crash; the recovery notice is suppressed by --test-open-file and is reviewed in source only.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
