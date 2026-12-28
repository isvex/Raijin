[CmdletBinding()]
param([switch]$PrepareDependencies)
$ErrorActionPreference='Stop'
$repo=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$rust=& (Join-Path $PSScriptRoot Ensure-NativeRust.ps1)
$run=Join-Path $repo ('.artifacts/native-builds/'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($run)
$oldPath=$env:PATH;$oldCargo=$env:CARGO_HOME;$oldRustc=$env:RUSTC;$oldFlags=$env:CARGO_ENCODED_RUSTFLAGS
try{
 $env:PATH=(Join-Path $rust.root bin)+';'+$env:PATH;$env:RUSTC=$rust.rustc;$env:CARGO_HOME=Join-Path $rust.root cargo-home
 [void][IO.Directory]::CreateDirectory($env:CARGO_HOME)
 # Error messages keep source paths: neutral names, so the DLL shows no user folder.
 $env:CARGO_ENCODED_RUSTFLAGS=@("--remap-path-prefix=$([IO.Path]::GetFullPath($env:CARGO_HOME))=cargo","--remap-path-prefix=$($repo.TrimEnd('\'))=raijin") -join [char]0x1f
 $cache=Join-Path $repo .artifacts/native-build-cache
 $manifest=Join-Path $repo Raijin/native/raijin-adblock/Cargo.toml
 if($PrepareDependencies){& $rust.cargo fetch --manifest-path $manifest --locked --target $rust.target;if($LASTEXITCODE -ne 0){throw 'Locked dependency preparation failed'}}
 & $rust.cargo test --manifest-path $manifest --target-dir $cache --locked --offline
 if($LASTEXITCODE -ne 0){throw 'Pinned native tests failed; source binaries unchanged.'}
 # `--crate-type cdylib` alone: with the test-only rlib beside it rustc skips link-time optimization without a word, and the DLL carries every library whole (5.4 instead of 3.2 MB).
 & $rust.cargo rustc --manifest-path $manifest --target-dir $cache --release --locked --offline --target $rust.target --lib --crate-type cdylib -- '-Clink-arg=-Wl,--no-insert-timestamp'
 if($LASTEXITCODE -ne 0){throw 'Pinned native release build failed; source binaries unchanged.'}
 $binary=Join-Path $run raijin_adblock.dll
 Copy-Item -LiteralPath (Join-Path $cache ($rust.target+'/release/raijin_adblock.dll')) -Destination $binary
 if((Get-Item -LiteralPath $binary).Length -gt 4MB){throw 'The engine DLL is larger than 4 MB: link-time optimization was probably skipped.'}
 if([Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($binary)) -match '[A-Za-z]:[\\/]Users[\\/]'){throw 'The engine DLL names a user folder.'}
 $result=[ordered]@{schema=1;target=$rust.target;compiler=$rust.version;binary=$binary;sha256=(Get-FileHash -LiteralPath $binary).Hash.ToLowerInvariant();sourceSha256=(Get-FileHash (Join-Path $repo Raijin/native/raijin-adblock/src/lib.rs)).Hash.ToLowerInvariant();lockSha256=(Get-FileHash (Join-Path $repo Raijin/native/raijin-adblock/Cargo.lock)).Hash.ToLowerInvariant();offline=$true;testsPassed=$true}
 [IO.File]::WriteAllText((Join-Path $run native-build.json),($result|ConvertTo-Json))
 [IO.File]::WriteAllText((Join-Path $repo .artifacts/latest-native-build.json),($result|ConvertTo-Json))
 $result|ConvertTo-Json
}finally{$env:PATH=$oldPath;$env:CARGO_HOME=$oldCargo;$env:RUSTC=$oldRustc;$env:CARGO_ENCODED_RUSTFLAGS=$oldFlags}
