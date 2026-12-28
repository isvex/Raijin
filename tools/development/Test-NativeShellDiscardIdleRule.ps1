[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The real 30-minute idle discard rule (about 33 minutes). See Test-NativeShellDiscardRules.ps1.
& (Join-Path $PSScriptRoot Test-NativeShellDiscardRules.ps1) -NativeExe $NativeExe -Output $Output -Rule Idle30
