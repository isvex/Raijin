[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# The toolbar downloads button (owner, 2026-12-10): hidden until something downloads; shown while downloading; after a download it stays
# until the user has looked (closed the panel or opened the Downloads page) with nothing still downloading; finished downloads from an
# earlier session count as seen. OWNED instance, own data folder, loopback server only; no keystrokes.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $p = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = "$value" }); if (!$ok) { throw "Failed: $name ($value)" } }
$root = Join-Path $env:LOCALAPPDATA ("RaijinDevTests\dlbutton-" + [guid]::NewGuid().ToString('N').Substring(0, 12)); $data = Join-Path $root 'profile'
$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); $port = $l.LocalEndpoint.Port; $l.Stop()
# /slow-N.bin: 4 MB sent over about 16 s; /fast-N.bin: 64 KB at once.
$srv = Start-Job -ArgumentList $port -ScriptBlock { param($port); $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port); $l.Start()
    try { while ($true) { $c = $l.AcceptTcpClient();$c.ReceiveTimeout=1000; try { $s = $c.GetStream(); $r = [IO.StreamReader]::new($s); $line = $r.ReadLine(); while ($r.ReadLine()) {}
        $name = (($line -split ' ')[1]).Trim('/'); $slow = $name -like 'slow*'; $size = if ($slow) { 4MB } else { 64KB }
        $h = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/octet-stream`r`nContent-Disposition: attachment; filename=$name`r`nContent-Length: $size`r`nConnection: close`r`n`r`n"); $s.Write($h, 0, $h.Length)
        $chunk = New-Object byte[] 32KB; for ($sent = 0; $sent -lt $size; $sent += 32KB) { $s.Write($chunk, 0, 32KB); if ($slow) { Start-Sleep -Milliseconds 125 } } } catch {} finally { $c.Dispose() } } } finally { $l.Stop() } }
function Start-One { $script:p = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file', '--test-eager-home') -PassThru; for ($i = 0; $i -lt 80 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 150; $p.Refresh() }; Start-Sleep 3 }
function State { Send-NativeCommand $p $data 'state'; Start-Sleep -Milliseconds 400; Get-Content (Join-Path $data 'native-downloads-state.txt') -Raw }
function Button { if ((State) -match 'button=(true|false)') { $matches[1] } else { '?' } }
function Running { ([regex]::Matches((State), '(?m)^d=.*;running=true;')).Count }
function Wait-Idle { for ($i = 0; $i -lt 60 -and (Running) -gt 0; $i++) { Start-Sleep -Milliseconds 250 } }
try {
    New-Item -ItemType Directory -Force $data | Out-Null
    Start-One
    Check 'no downloads: no downloads button' ((Button) -eq 'false') (Button)
    Start-Sleep 3 # A brand-new profile's engine can abort a page started in its first moments (traced 2026-12-17, as in Test-NativeShellDownloads)
    Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/slow-1.bin"; Start-Sleep 1.5
    Check 'a download in progress shows the button' ((Running) -gt 0 -and (Button) -eq 'true') "running=$(Running) button=$(Button)"
    Send-NativeCommand $p $data 'downloads'; Start-Sleep 0.5; Send-NativeCommand $p $data 'downloads-hide'; Start-Sleep 0.8
    $st=State; Check 'closing the panel while it still downloads keeps the button' ((Button) -eq 'true') (($st -split "`n" | Select-Object -First 3) -join ' || ')
    Wait-Idle; Start-Sleep 0.5
    Check 'a download that finished unseen keeps the button' ((Running) -eq 0 -and (Button) -eq 'true') "running=$(Running) button=$(Button)"
    Send-NativeCommand $p $data 'downloads'; Start-Sleep 0.5
    Check 'the open panel keeps its button' ((Button) -eq 'true') (Button)
    Send-NativeCommand $p $data 'downloads-hide'; Start-Sleep 0.8
    Check 'closing the panel with everything done hides the button' ((Button) -eq 'false') (Button)
    Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/fast-2.bin"; Start-Sleep 1.5; Wait-Idle
    Check 'a new download brings the button back' ((Button) -eq 'true') (Button)
    Send-NativeCommand $p $data 'downloads-full'; Start-Sleep 1
    Check 'opening the Downloads page counts as seen' ((Button) -eq 'false') (Button)
    Check 'the downloads stay listed' (([regex]::Matches((State), '(?m)^d=')).Count -ge 2) 'rows'
    Stop-NativeFixture $p $data; $p = $null; Start-Sleep 1
    Start-One
    Check 'after a restart finished downloads count as seen' ((Button) -eq 'false' -and ([regex]::Matches((State), '(?m)^d=')).Count -ge 2) "button=$(Button)"
    Stop-NativeFixture $p $data; $p = $null
} catch { $failure = $_.Exception.Message } finally {
    if ($p -and !$p.HasExited) { $p.Kill() }
    Stop-Job $srv; Remove-Job $srv; Start-Sleep 1
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    if (!$failure -and $checks.Count -lt 10) { $failure = 'did not complete' }
    @{ checks = $checks; failure = $failure } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Output -Encoding utf8
}
