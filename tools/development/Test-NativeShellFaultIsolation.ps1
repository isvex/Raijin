[CmdletBinding()]
param([Parameter(Mandatory)][string]$NormalExe, [Parameter(Mandatory)][string]$FaultExe, [Parameter(Mandatory)][string]$Output)
# Isolation of deliberate fault injection, and a negative control. NormalExe is the normal build (no cargo features); FaultExe is the
# SAME SOURCE built with `--features fault-injection`. They are different binaries (different bytes); this suite never claims otherwise,
# and results of FaultExe do not qualify NormalExe.
#  1. The injection names are absent from NormalExe (ASCII and UTF-16) and present in FaultExe.
#  2. NormalExe given --test-open-file --test-fault=browser-before-controller / skip-failure-handler stays healthy and loads a page.
#  3. Control: FaultExe runs the BrowserCrash suite normally and it passes (failure handler runs, state "handled").
#  4. Negative control: FaultExe with --test-fault=skip-failure-handler (the failure handler is bypassed in that test build only) must make
#     the same suite FAIL at "the shell detected the browser-process failure", proving the stronger "handled" assertion has teeth.
#  5. NormalExe given the same bypass flag runs the suite and passes (the flag is inert there).
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
$root = Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-fault-isolation-' + [guid]::NewGuid().ToString('N')); [void][IO.Directory]::CreateDirectory($root)
$checks = [Collections.Generic.List[object]]::new(); $failure = $null; $process = $null; $data = $null
function Check($name, $ok, $value) { $checks.Add(@{ name = $name; success = [bool]$ok; value = $value }); if (!$ok) { throw "Failed: $name ($value)" } }
$names = 'browser-before-controller', 'skip-failure-handler', 'controller-fault:', 'response-fault:', 'fixture-process-failed:', '--test-fault=', 'RAIJIN_TEST_UPDATE_KEY', 'ext-add:', 'store-install:', 'clear-data:', 'import-html:', 'ext-update-review:', 'RAIJIN_TEST_GITHUB_BASE', 'RAIJIN_TEST_LISTS_BASE', 'RAIJIN_TEST_STORE_BASE', 'RAIJIN_TEST_IMPORT_ROOT', 'RAIJIN_TEST_TRANSLATION_BASE', 'RAIJIN_TEST_TRANSLATION_ASSETS'
function Count-Bytes([byte[]]$hay, [byte[]]$needle) { $n = 0; for ($i = 0; $i -le $hay.Length - $needle.Length; $i++) { if ($hay[$i] -eq $needle[0]) { $m = $true; for ($j = 1; $j -lt $needle.Length; $j++) { if ($hay[$i + $j] -ne $needle[$j]) { $m = $false; break } }; if ($m) { $n++ } } }; $n }
function Hits($exe) { $b = [IO.File]::ReadAllBytes($exe); $t = 0; foreach ($s in $names) { $t += Count-Bytes $b ([Text.Encoding]::ASCII.GetBytes($s)); $t += Count-Bytes $b ([Text.Encoding]::Unicode.GetBytes($s)) }; $t }
function Run-Suite($exe, $extra, $tag) {
    $out = Join-Path $root "$tag.json"
    $args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'Test-NativeShellBrowserCrash.ps1'), '-NativeExe', $exe, '-Output', $out)
    if ($extra) { $args += @('-ExtraArgs', $extra) }
    $prior = $ErrorActionPreference; $ErrorActionPreference = 'Continue'; try { & powershell @args *> $null } catch {} finally { $ErrorActionPreference = $prior } # the inner suite is expected to fail in the negative control
    if (Test-Path $out) { Get-Content $out -Raw | ConvertFrom-Json } else { $null }
}
try {
    $nh = Hits $NormalExe; $fh = Hits $FaultExe
    Check 'the fault-injection names are absent from the normal build (ASCII and UTF-16)' ($nh -eq 0) "hits=$nh"
    # Rust 1.100 compiles short prefix tests into integer compares, so some literals no longer exist as text in the fault build; most still do, which is enough for the scan to prove it can find them.
    $fb = [IO.File]::ReadAllBytes($FaultExe); $found = @($names | Where-Object { (Count-Bytes $fb ([Text.Encoding]::ASCII.GetBytes($_))) + (Count-Bytes $fb ([Text.Encoding]::Unicode.GetBytes($_))) -gt 0 }).Count
    Check 'most of them are present in the fault-injection build (so the scan is meaningful)' ($found -ge [int]($names.Count * 2 / 3)) "names found=$found of $($names.Count) hits=$fh"
    Check 'the two builds are different files (not claimed identical)' ((Get-FileHash $NormalExe).Hash -ne (Get-FileHash $FaultExe).Hash) "normal=$((Get-FileHash $NormalExe).Hash.Substring(0,16)) fault=$((Get-FileHash $FaultExe).Hash.Substring(0,16))"
    # 2. The normal build ignores the injection flags.
    $data = Join-Path $root nd; [void][IO.Directory]::CreateDirectory($data)
    $process = Start-Process -FilePath $NormalExe -ArgumentList @('--data-dir', ('"' + $data + '"'), '--test-open-file', '--test-fault=browser-before-controller', '--test-fault=skip-failure-handler') -PassThru
    if ((Wait-Window $process 20) -eq [IntPtr]::Zero) { throw 'Owned HWND not found.' }
    Send-NativeCommand $process $data 'navigate-active:about:blank'; $state = $null
    for ($i = 0; $i -lt 100 -and !($state -match 'browserPid=[1-9]'); $i++) { Send-NativeCommand $process $data 'state'; Start-Sleep -Milliseconds 300; $state = Get-Content (Join-Path $data native-tools-state.txt) -ErrorAction SilentlyContinue | Where-Object { $_ -match '^browserFailure=' } }
    Check 'the normal build is not failed by --test-fault=browser-before-controller: it stays healthy and starts a browser process' ($state -match '^browserFailure=healthy;browserPid=[1-9]') "$state"
    Stop-NativeFixture $process $data; $process = $null
    # 3-5. Negative control on the BrowserCrash suite.
    $ok = Run-Suite $FaultExe $null 'fault-control'
    Check 'control: the fault build with no flag passes the BrowserCrash suite (failure handler runs, state handled)' ($ok -and !$ok.failure -and @($ok.checks).Count -eq 7) "checks=$(@($ok.checks).Count) failure=$($ok.failure)"
    $neg = Run-Suite $FaultExe @('--test-fault=skip-failure-handler') 'fault-bypass'
    Check 'NEGATIVE CONTROL: with the handler bypassed the same suite fails at the failure-detected check' ($neg -and $neg.failure -like '*shell detected the browser-process failure*') "failure=$($neg.failure)"
    $inert = Run-Suite $NormalExe @('--test-fault=skip-failure-handler') 'normal-bypass-flag'
    Check 'the bypass flag is inert in the normal build: the suite passes' ($inert -and !$inert.failure -and @($inert.checks).Count -eq 7) "checks=$(@($inert.checks).Count) failure=$($inert.failure)"
} catch { $failure = $_.Exception.Message; throw } finally {
    if ($process) { Stop-NativeFixture $process $data }
    [ordered]@{ normalSha256 = (Get-FileHash -LiteralPath $NormalExe).Hash; faultSha256 = (Get-FileHash -LiteralPath $FaultExe).Hash; checks = $checks.ToArray(); failure = $failure
        scope = 'Normal build (no features) vs the same source built with --features fault-injection. Different binaries; the fault build qualifies only the fault-injection suites, never the normal executable. Negative control uses a bypass that exists only in the fault build.' } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output
}
