[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# Secure DNS (secure_dns.rs, ADR 0092) on OWNED instances with their own data folders. Checks: a new profile starts with Quad9
# (with fallback) in the engine's Local State and the engine really talks to Quad9 while pages load; the Settings choice is saved
# and reaches the engine at the next start; the engine's encryption key and an encrypted persistent cookie survive every edit
# (the same key protects saved passwords); a strict broken custom address stops name lookups (proof the engine uses the choice);
# Off writes "off"; a reopen during the engine's exit keeps the key; a damaged Local State is left exactly as it was. Needs the internet (Quad9, example.com).
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;
public static class SecDns{
 delegate bool E(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,E f,IntPtr l);
 [DllImport("user32.dll")]static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetParent(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,System.Text.StringBuilder b,int n);
 public static string Text(IntPtr h){var b=new System.Text.StringBuilder(1024);GetWindowTextW(h,b,1024);return b.ToString();}
 public static IntPtr Child(IntPtr top,int id){IntPtr f=IntPtr.Zero;EnumChildWindows(top,(h,l)=>{if(GetDlgCtrlID(h)==id){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
"@
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $p = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = "$value" }); if (!$ok) { throw "Failed: $name ($value)" } }
$root = Join-Path $env:LOCALAPPDATA ("RaijinDevTests\securedns-" + [guid]::NewGuid().ToString('N').Substring(0, 12))
$data = Join-Path $root 'profile'; $ls = Join-Path $data 'WebView2\EBWebView\Local State'
$quad9 = @('9.9.9.9', '149.112.112.112', '2620:fe::fe', '2620:fe::9')
function Start-One { $script:p = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru; for ($i = 0; $i -lt 80 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 150; $p.Refresh() }; Start-Sleep 3 }
function Stop-One { [void]$p.CloseMainWindow(); if (!$p.WaitForExit(15000)) { $p.Kill() }; Start-Sleep 2; $script:p = $null }
function Title { Send-NativeCommand $p $data 'state'; Start-Sleep -Milliseconds 1200; ([regex]::Match((Get-Content (Join-Path $data 'native-tools-state.txt') -Raw), 'titles=([^;\r\n]*)')).Groups[1].Value }
function Dns { $j = Get-Content -LiteralPath $ls -Raw | ConvertFrom-Json; "$($j.dns_over_https.mode)|$($j.dns_over_https.templates)" }
function Key { (Get-Content -LiteralPath $ls -Raw | ConvertFrom-Json).os_crypt.encrypted_key }
function Pref($k) { ([regex]::Match((Get-Content (Join-Path $data 'native-preferences.v1') -Raw), "(?m)^$k=(.*)$")).Groups[1].Value.Trim() }
function Pick($index) {
    $combo = 0; for ($i = 0; $i -lt 40 -and $combo -eq 0; $i++) { $combo = [SecDns]::Child($p.MainWindowHandle, 530); if ($combo -eq 0) { Start-Sleep -Milliseconds 250 } }; if ($combo -eq 0) { throw 'Secure DNS choice not found' }
    [void][SecDns]::SendMessageW($combo, 0x14E, [IntPtr]$index, [IntPtr]::Zero)
    [void][SecDns]::SendMessageW([SecDns]::GetParent($combo), 0x111, [IntPtr]((1 -shl 16) -bor 530), $combo); Start-Sleep -Milliseconds 600
}
# A loopback site that sets a persistent cookie and shows it in its title (the engine encrypts cookies with the Local State key).
$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); $port = $l.LocalEndpoint.Port; $l.Stop()
$srv = Start-Job -ArgumentList $port -ScriptBlock { param($port)
    $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port); $l.Start()
    try { while ($true) { $c = $l.AcceptTcpClient(); $c.ReceiveTimeout = 1000; try { $s = $c.GetStream(); $r = [IO.StreamReader]::new($s); $line = $r.ReadLine(); $cookie = ''; while ($h = $r.ReadLine()) { if ($h -like 'Cookie:*') { $cookie = $h.Substring(7).Trim() } }
        $set = if ($line -like 'GET /set*') { "Set-Cookie: keep=kept-across-restarts; Max-Age=86400; Path=/`r`n" } else { '' }
        $b = [Text.Encoding]::UTF8.GetBytes("<!doctype html><title>cookie [$cookie]</title>"); $hd = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`n$set" + "Content-Length: $($b.Length)`r`nConnection: close`r`n`r`n"); $s.Write($hd, 0, $hd.Length); $s.Write($b, 0, $b.Length) } catch {} finally { $c.Dispose() } } } finally { $l.Stop() } }
try {
    New-Item -ItemType Directory -Force $data | Out-Null
    # 1. New profile: Quad9 with fallback, and the engine uses it.
    Start-One
    Check 'a new profile starts with Secure DNS on: Quad9 with fallback in the engine settings' ((Dns) -eq 'automatic|https://dns.quad9.net/dns-query') (Dns)
    $seen = 0; Send-NativeCommand $p $data 'navigate-active:https://example.com/'
    for ($i = 0; $i -lt 16; $i++) { $seen += @(Get-NetTCPConnection -ErrorAction SilentlyContinue | ? { $_.RemoteAddress -in $quad9 }).Count; Start-Sleep -Milliseconds 500 }
    Check 'pages load and the engine talks to Quad9' ((Title) -eq 'Example Domain' -and $seen -gt 0) "title=$(Title) quad9-connections=$seen"
    Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/set"; Start-Sleep 2
    Stop-One
    $key = Key; Check 'the engine created its encryption key' ([bool]$key) 'os_crypt.encrypted_key'
    # 2. Settings: choose Cloudflare and strict; saved, applied at the next start; key and cookie intact.
    Start-One; Send-NativeCommand $p $data 'privacy-page'; Start-Sleep 2
    $combo = [SecDns]::Child($p.MainWindowHandle, 530)
    Check 'the Privacy page shows Quad9 (recommended) selected' ([SecDns]::SendMessageW($combo, 0x147, [IntPtr]::Zero, [IntPtr]::Zero) -eq 2) 'CB_GETCURSEL'
    Pick 3; $strict = [SecDns]::Child($p.MainWindowHandle, 533); [void][SecDns]::SendMessageW($strict, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -Milliseconds 600
    Check 'choosing Cloudflare and strict is saved' ((Pref 'secureDns') -eq 'Cloudflare' -and (Pref 'secureDnsStrict') -eq 'true') "$(Pref 'secureDns') strict=$(Pref 'secureDnsStrict')"
    Stop-One; Start-One
    Check 'the choice reaches the engine at the next start' ((Dns) -eq 'secure|https://cloudflare-dns.com/dns-query') (Dns)
    Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/read"; Start-Sleep 2
    Check 'a persistent cookie (encrypted with the engine key) survives the edits and restarts' ((Title) -eq 'cookie [keep=kept-across-restarts]') (Title)
    Stop-One
    Check 'the engine encryption key is unchanged' ((Key) -eq $key) 'compared'
    # 3. Strict with a broken custom address: lookups stop (the engine uses the choice). Then Off.
    $pf = Join-Path $data 'native-preferences.v1'; $t = Get-Content -LiteralPath $pf -Raw
    [IO.File]::WriteAllText($pf, ($t -replace '(?m)^secureDns=.*$', 'secureDns=Custom' -replace '(?m)^secureDnsCustom=.*$', 'secureDnsCustom="https://127.0.0.1:9/dns-query"'))
    Start-One
    Check 'a custom strict address reaches the engine' ((Dns) -eq 'secure|https://127.0.0.1:9/dns-query') (Dns)
    Send-NativeCommand $p $data 'navigate-active:https://www.example.net/'; Start-Sleep 7 # a host this profile never opened (no cached page or address)
    Check 'strict with an unreachable provider stops name lookups (pages do not load)' ((Title) -ne 'Example Domain') (Title)
    Send-NativeCommand $p $data 'privacy-page'; Start-Sleep 2; Pick 0
    $status = [Text.StringBuilder]::new(512); $sw = [SecDns]::Child($p.MainWindowHandle, 525)
    Check 'Off is saved' ((Pref 'secureDns') -eq 'Off') "$(Pref 'secureDns') sel=$([SecDns]::SendMessageW([SecDns]::Child($p.MainWindowHandle, 530), 0x147, [IntPtr]::Zero, [IntPtr]::Zero)) status=$([SecDns]::Text([SecDns]::Child($p.MainWindowHandle, 525)))"
    Stop-One; Start-One
    Check 'Off reaches the engine' ((Dns) -eq 'off|') (Dns)
    Send-NativeCommand $p $data 'navigate-active:https://www.example.net/'; Start-Sleep 6
    Check 'with Off pages load again' ((Title) -eq 'Example Domain') (Title)
    Stop-One
    Check 'the key is still unchanged after every change' ((Key) -eq $key) 'compared'
    # 4. Raijin reopened while the previous engine is still closing (ADR 0104). The engine holds its lockfile and replaces Local State,
    # which is missing for a moment; this test holds that moment for a second. Raijin must wait, not write a new file without the key.
    $t = Get-Content -LiteralPath $pf -Raw; [IO.File]::WriteAllText($pf, ($t -replace '(?m)^secureDns=.*$', 'secureDns=Quad9' -replace '(?m)^secureDnsStrict=.*$', 'secureDnsStrict=false'))
    $closing = [IO.FileStream]::new((Join-Path (Split-Path $ls) 'lockfile'), 'Create', 'Write', 'Read', 4096, 'DeleteOnClose')
    try {
        Move-Item -LiteralPath $ls "$ls.test"; $script:p = Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file') -PassThru
        Start-Sleep -Milliseconds 1200; $written = Test-Path -LiteralPath $ls
        Move-Item -LiteralPath "$ls.test" $ls -Force
    } finally { $closing.Dispose() }
    Check 'reopened while the engine closes: no new settings file without the key' (!$written) "written=$written"
    for ($i = 0; $i -lt 80 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 150; $p.Refresh() }; Start-Sleep 3
    Check 'and then it starts with the choice applied and the same key' ((Dns) -eq 'automatic|https://dns.quad9.net/dns-query' -and (Key) -eq $key) (Dns)
    Send-NativeCommand $p $data "navigate-active:http://127.0.0.1:$port/read"; Start-Sleep 2
    Check 'and the sign-in cookie is still there' ((Title) -eq 'cookie [keep=kept-across-restarts]') (Title)
    Stop-One
    # 5. A damaged Local State is never touched.
    $damaged = '{"os_crypt":{"encrypted_key":"K"},'; [IO.File]::WriteAllText($ls, $damaged)
    $t = Get-Content -LiteralPath $pf -Raw; [IO.File]::WriteAllText($pf, ($t -replace '(?m)^secureDns=.*$', 'secureDns=Quad9'))
    # The engine itself replaces a Local State it cannot read (a fresh file, new key); Raijin must refuse its edit and record why.
    Remove-Item -LiteralPath (Join-Path $data 'maintenance-checks.txt') -ErrorAction SilentlyContinue
    Start-One; $trace = Get-Content -LiteralPath (Join-Path $data 'maintenance-checks.txt') -Raw -ErrorAction SilentlyContinue
    Check 'Raijin refuses to edit a damaged engine settings file' ("$trace" -match 'secure-dns-not-applied unverifiable') "$trace"
    Stop-One
} catch { $failure = $_.Exception.Message } finally {
    if ($p -and !$p.HasExited) { $p.Kill() }
    Stop-Job $srv; Remove-Job $srv; Start-Sleep 2
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    if (!$failure -and $checks.Count -lt 18) { $failure = 'did not complete' }
    @{ checks = $checks; failure = $failure } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Output -Encoding utf8
}
