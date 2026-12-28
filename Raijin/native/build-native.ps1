param([ValidateSet('x86_64-pc-windows-gnu')][string]$Target='x86_64-pc-windows-gnu',[switch]$PrepareDependencies)
$ErrorActionPreference='Stop'
# Compatibility entry point: isolate outputs; never overwrite source pins or checkpoints.
& (Join-Path $PSScriptRoot '../../tools/development/Build-NativeCandidate.ps1') -PrepareDependencies:$PrepareDependencies
