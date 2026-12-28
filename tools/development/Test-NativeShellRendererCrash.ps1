[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output, [switch]$CheckReloadButton)
# Real renderer-crash qualification on an OWNED instance only. The renderer is terminated with Stop-Process, but only a
# msedgewebview2 --type=renderer process that is a descendant of the owned Raijin process and runs against its owned
# --user-data-dir (never anything else). Checks: the shell survives, the sibling tab keeps working, and every tab reaches the
# loopback origin again after recovery. It does not use CDP/debugging and does not weaken any machine policy.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
if($CheckReloadButton -and -not ('RaijinRendererButton' -as [type])) {
 Add-Type -Namespace '' -Name RaijinRendererButton -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr owner, int id);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);
'@
}
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-renderer-crash-' + [guid]::NewGuid().ToString('N'))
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
try {
    $process = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
    $main = Wait-Window $process 20
    if ($main -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }
    $base = "http://127.0.0.1:$port"
    Send-NativeCommand $process $data "navigate-active:$base/first`nnew-tab`nnavigate-active:$base/second"
    Check 'both tabs reach the loopback origin' ((Wait-Seen '/first') -and (Wait-Seen '/second')) ((@(Get-Content -LiteralPath $requests) -join ','))
    if($CheckReloadButton) {
        $before = @(Get-Content -LiteralPath $requests | Where-Object { $_ -eq '/second' }).Count
        Send-NativeCommand $process $data 'fixture-process-failed:1'
        $button = [IntPtr]::Zero
        for($i=0; $i -lt 60; $i++) {
            $button = [RaijinRendererButton]::GetDlgItem($main,971)
            if([RaijinRendererButton]::IsWindowVisible($button)) { break }
            Start-Sleep -Milliseconds 100
        }
        Check 'the affected tab exposes its own Reload page control' ([RaijinRendererButton]::IsWindowVisible($button)) 'owned fault build only'
        [void][RaijinRendererButton]::PostMessageW($main,0x0111,[IntPtr]971,$button)
        $after=$before
        for($i=0; $i -lt 100 -and $after -le $before; $i++) {
            Start-Sleep -Milliseconds 100
            $after = @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_ -eq '/second' }).Count
        }
        Check 'Reload page reloads the existing tab and dismisses its recovery action' ($after -gt $before -and ![RaijinRendererButton]::IsWindowVisible($button)) "requests before=$before after=$after"
    }
    Start-Sleep -Seconds 2
    $renderers = Owned-Renderers $process.Id
    Check 'owned renderer processes are identifiable (owned tree and owned user-data-dir only)' ($renderers.Count -ge 1) "count=$($renderers.Count)"
    $victim = $renderers | Select-Object -First 1
    $survivors = @($renderers | Where-Object { $_.ProcessId -ne $victim.ProcessId })
    Stop-Process -Id $victim.ProcessId -Force
    Start-Sleep -Seconds 3
    $process.Refresh()
    Check 'the Raijin shell survives a renderer crash' (!$process.HasExited) "pid=$($process.Id)"
    foreach ($tab in 0, 1) {
        Send-NativeCommand $process $data "select:$tab`nnavigate-active:$base/after-$tab"
        Check "tab $tab reaches the origin again after the crash" (Wait-Seen "/after-$tab") ((@(Get-Content -LiteralPath $requests) -join ','))
    }
    $process.Refresh()
    Check 'the shell is still responsive after recovery' (!$process.HasExited -and $process.Responding) "responding=$($process.Responding)"
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($process) { Stop-NativeFixture $process $data }
    Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; checks = $checks.ToArray(); failure = $failure
        scope = 'Owned instance, owned user-data-dir, loopback GET fixtures. A real renderer process was terminated (Stop-Process); this is not a CDP Page.crash and does not exercise the browser-process crash or startup-restore cases.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
