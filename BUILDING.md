# Building Raijin

You need 64-bit Windows 11 and an internet connection for the first build. No Visual Studio is needed. Run the commands in PowerShell from
the repository folder.

## 1. The ad-block engine

```powershell
& tools\development\Build-NativeCandidate.ps1 -PrepareDependencies
$built = Get-Content .artifacts\latest-native-build.json -Raw | ConvertFrom-Json
Copy-Item $built.binary Raijin\native\raijin-shell\binaries\raijin_adblock.dll
Set-Content Raijin\native\raijin-shell\binaries\native-binaries.json (@{ 'raijin_adblock.dll' = $built.sha256 } | ConvertTo-Json)
```

This downloads the exact Rust compiler Raijin uses (1.100.1) to `%USERPROFILE%\.cache\raijin-toolchains` and checks its hash, then tests and
builds `raijin_adblock.dll`. The browser checks the engine against the hash in `native-binaries.json`.

## 2. The browser

```powershell
$rust = & tools\development\Ensure-NativeRust.ps1
$env:PATH = "$($rust.root)\bin;$env:PATH"; $env:RUSTC = $rust.rustc
Push-Location Raijin\native\raijin-shell
& $rust.cargo test --locked --target $rust.target
& $rust.cargo build --release --locked --target $rust.target
Pop-Location
```

The browser itself uses no outside Rust libraries. The program is
`Raijin\native\raijin-shell\target\x86_64-pc-windows-gnu\release\RaijinNative.exe`.

## 3. A folder that runs

Raijin also needs the filter list bundle and `WebView2Loader.dll`. Download `Raijin-<version>-win-x64.zip` from the
[releases](https://github.com/isvex/Raijin/releases), unpack it, and pass that folder as `-Consumer`:

```powershell
& tools\development\Prepare-NativeShellRun.ps1 -NativeExe Raijin\native\raijin-shell\target\x86_64-pc-windows-gnu\release\RaijinNative.exe `
  -Consumer C:\path\to\unpacked-release -OutputDirectory .artifacts\native-shell-0.10.251-qa1
& .artifacts\native-shell-0.10.251-qa1\RaijinNative.exe --data-dir "$pwd\.artifacts\my-test-profile"
```

Use `--data-dir` so that a test build never touches the profile of an installed Raijin.

## 4. Browser tests (optional)

The suites open real windows and take about 40 minutes. They need a second build with test hooks, which is never shipped:

```powershell
Push-Location Raijin\native\raijin-shell
& $rust.cargo build --release --locked --target $rust.target --features fault-injection --target-dir target-fault
Pop-Location
& tools\development\Run-NativeShellRegressions.ps1 -Version 0.10.251 -QaTag qa1 -SkipLongRules `
  -FaultExe <a folder prepared as in step 3 from the target-fault program>\RaijinNative.exe
```

`Maintenance` and `FilterWorker` report a missing `PublicRuleFixture`: they need a saved filter-list cache that is not in this repository.
A few suites outside that run (for example `Test-NativeShellCsp.ps1`) take `-ListsDirectory`, a folder with your own filter-list `.txt` files.

The scripts and code comments mention ADRs and `docs/` files. Those are internal notes and are not part of this repository.
