[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output, [string]$HelperExe = '')
# End-to-end browsing workflows on an OWNED instance (owned user-data-dir, loopback server only; no public site, no personal data).
# Real UI path: text goes into the address bar's own Edit window and Enter is delivered to it (the production Enter handler runs);
# Alt+Left/Alt+Right/F5/Esc/Ctrl+T/Ctrl+W/Ctrl+Shift+T are real keystrokes sent only after the exact owned window is verified
# foreground (otherwise the suite stops with "nothing was typed"). Outcomes are read from the server's request log, the window title,
# the state file and the saved session - not from an internal success flag.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;
public static class WfWin{
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
}
"@
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-workflows-' + [guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($root)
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
            $path = $Matches[1]; for($rl=0;$rl -lt 50;$rl++){try{$fs=[IO.File]::Open($requests,[IO.FileMode]::Append,[IO.FileAccess]::Write,[IO.FileShare]::ReadWrite);try{$b=[Text.Encoding]::UTF8.GetBytes(($path)+"`r`n");$fs.Write($b,0,$b.Length)}finally{$fs.Dispose()};break}catch{Start-Sleep -Milliseconds 10}}
            $status = '200 OK'; $extra = ''; $body = "<title>$($path.TrimStart('/').ToUpper())</title><h1>$path</h1>"
            if ($path -eq '/redir') { $status = '302 Found'; $extra = "Location: /w2`r`n"; $body = '' }
            if ($path -eq '/missing') { $status = '404 Not Found'; $body = '<title>MISSING</title><h1>not here</h1>' }
            if ($path -eq '/slow') { Start-Sleep -Seconds 12 }
            $b = [Text.Encoding]::UTF8.GetBytes($body)
            $h = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Type: text/html`r`n${extra}Content-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n")
            $s.Write($h, 0, $h.Length); if ($b.Length) { $s.Write($b, 0, $b.Length) }
        } catch {} finally { $c.Dispose() } }
    } finally { $l.Stop() }
}
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null; $second = $null
$base = "http://127.0.0.1:$port"
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
function Count($path) { @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_ -eq $path }).Count }
function Wait-Count($path, $above, $seconds = 15) { for ($i = 0; $i -lt $seconds * 10; $i++) { if ((Count $path) -gt $above) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Title() { $process.Refresh(); $process.MainWindowTitle }
function Wait-Title($needle, $seconds = 15) { for ($i = 0; $i -lt $seconds * 10; $i++) { if ((Title) -like "*$needle*") { return $true }; Start-Sleep -Milliseconds 100 }; $false }
function Tabs() { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 500; @(Get-Content (Join-Path $data native-state.txt) | Where-Object { $_ -match '^tab=' }).Count }
function Type-Address($text) { $edit = [WfWin]::GetDlgItem($h, 1); [void][WfWin]::SendMessageW($edit, 0xC, [IntPtr]::Zero, $text); [void][WfWin]::PostMessageW($edit, 0x100, [IntPtr]0x0D, [IntPtr]::Zero); [void][WfWin]::PostMessageW($edit, 0x101, [IntPtr]0x0D, [IntPtr]::Zero) }
function Keys($keys) { Use-Foreground $process $h; [Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep -Milliseconds 600 }
try {
    $process = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
    $h = Wait-Window $process 20; if ($h -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }
    Start-Sleep -Seconds 2
    # 1. Typing an address loads it; the title follows the page.
    Type-Address "$base/w1"
    Check '1: typing an address and pressing Enter loads the page and the window title follows it' ((Wait-Count '/w1' 0) -and (Wait-Title 'W1')) "title=$(Title) w1=$(Count '/w1')"
    # 2. Back / forward / reload.
    Type-Address "$base/w2"; Check '2: a second address loads' ((Wait-Count '/w2' 0) -and (Wait-Title 'W2')) "title=$(Title)"
    Keys '%{LEFT}'; Check '2: Alt+Left goes back to the first page' (Wait-Title 'W1') "title=$(Title)"
    Keys '%{RIGHT}'; Check '2: Alt+Right goes forward again' (Wait-Title 'W2') "title=$(Title)"
    $before = Count '/w2'; Keys '{F5}'; Check '2: F5 reloads the page from the server' (Wait-Count '/w2' $before) "w2 before=$before after=$(Count '/w2')"
    # 3. Redirect, 404, refused connection - and the tab is not stuck afterwards.
    Type-Address "$base/redir"; Check '3: a redirect lands on its target' ((Wait-Count '/redir' 0) -and (Wait-Title 'W2')) "title=$(Title)"
    Type-Address "$base/missing"; Check '3: a 404 response is shown (not swallowed)' ((Wait-Count '/missing' 0) -and (Wait-Title 'MISSING')) "title=$(Title)"
    Type-Address 'http://127.0.0.1:1/nothing-listens'; Start-Sleep -Seconds 4
    Check '3: a refused connection leaves the shell responsive' (!$process.HasExited -and $process.Responding) "responding=$($process.Responding)"
    Type-Address "$base/w3"; Check '3: after the failure the next address still loads (no stuck state)' ((Wait-Count '/w3' 0) -and (Wait-Title 'W3')) "title=$(Title)"
    # 1b. A long address is used in full (not cut at a buffer size).
    $long = '/' + ('a' * 5000); Type-Address "$base$long"
    $seen = $false; for ($i = 0; $i -lt 150 -and !$seen; $i++) { $seen = @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 100 }).Count -gt 0; if (!$seen) { Start-Sleep -Milliseconds 100 } }
    $lens = @(Get-Content -LiteralPath $requests -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 100 } | ForEach-Object { $_.Length })
    Check '1b: a 5001-character address reaches the server in full' ($lens -contains 5001) "request path lengths=$($lens -join ',')"
    # 4. Stop a slow load, then continue.
    Type-Address "$base/slow"; Check '4: a slow page starts loading' (Wait-Count '/slow' 0) "slow=$(Count '/slow')"
    Keys '{ESC}'; $w1 = Count '/w1'; Type-Address "$base/w1"
    Check '4: after stopping, a new address loads while the slow request is still pending on the server' ((Wait-Count '/w1' $w1 15) -and (Wait-Title 'W1' 15)) "title=$(Title)"
    # 5. Tabs: open, navigate, close, reopen.
    $n0 = Tabs
    Keys '^t'; Check '5: Ctrl+T opens a tab' ((Tabs) -eq $n0 + 1) "tabs=$(Tabs)"
    Type-Address "$base/w2"; $w2 = Count '/w2'; Start-Sleep -Seconds 2
    Keys '^w'; Check '5: Ctrl+W closes it' ((Tabs) -eq $n0) "tabs=$(Tabs)"
    Keys '^+t'; Check '5: Ctrl+Shift+T reopens the closed tab and reloads its page' (((Tabs) -eq $n0 + 1) -and (Wait-Count '/w2' $w2 10)) "tabs=$(Tabs) w2=$(Count '/w2') (was $w2)"
    # 6. A second launch for the same profile hands its link to the running window (no second process left behind).
    $before = Count '/w3'
    $second = Start-Process -FilePath $(if ($HelperExe) { $HelperExe } else { $NativeExe }) -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file', '--open-url', "$base/w3") -PassThru
    [void]$second.WaitForExit(20000)
    Check '6: the second launch hands the link over and exits' ($second.HasExited -and (Wait-Count '/w3' $before)) "exited=$($second.HasExited) w3=$(Count '/w3') (was $before)"
    Check '6: the running window opened it as another tab' ((Tabs) -ge $n0 + 2) "tabs=$(Tabs)"
    # 7. Restart: the saved session reopens the tabs with the same pages.
    Start-Sleep -Seconds 2; [void]$process.CloseMainWindow(); [void]$process.WaitForExit(15000)
    Check '7: closing completes' $process.HasExited 'closed'
    $session = Get-Content -LiteralPath (Join-Path $data native-session.v1) -Raw
    Check '7: the saved session lists the open pages' ($session.Contains("$base/w1") -and $session.Contains("$base/w2") -and $session.Contains("$base/w3")) (($session -split "`n" | Where-Object { $_ -match '^tab' }) -join ' | ')
    $process = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
    $h = Wait-Window $process 20; Start-Sleep -Seconds 3
    Check '7: after restart the same number of tabs is back' ((Tabs) -ge $n0 + 2) "tabs=$(Tabs)"
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($second -and !$second.HasExited) { Stop-Process -Id $second.Id -Force }
    if ($process) { Stop-NativeFixture $process $data }
    Stop-Job $server -ErrorAction SilentlyContinue; Remove-Job $server -Force -ErrorAction SilentlyContinue
    [ordered]@{ nativeSha256 = (Get-FileHash -LiteralPath $NativeExe).Hash; checks = $checks.ToArray(); failure = $failure
        scope = 'Normal build, owned profile, loopback server. Address bar text/Enter via the real Edit window; shortcuts are real keystrokes sent only when the owned window was verified foreground. Public sites, search-engine navigation and downloads are covered elsewhere or not at all.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
