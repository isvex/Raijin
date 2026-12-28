[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The real 5-minute discard rule under memory pressure (about 8 minutes; the fault build pretends 90 % memory use). See Test-NativeShellDiscardRules.ps1.
& (Join-Path $PSScriptRoot Test-NativeShellDiscardRules.ps1) -NativeExe $NativeExe -Output $Output -Rule Pressure5
