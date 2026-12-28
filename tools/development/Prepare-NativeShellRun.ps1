[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$NativeExe,
 [Parameter(Mandatory)][string]$Consumer,
 [Parameter(Mandatory)][string]$OutputDirectory,
 # Public filter cache produced by WPF in an owned disposable test profile. Never supply personal profile data.
 [string]$PublicRuleCache,
 [string]$SupplementIndex,
 # Obsolete since native 0.9.74: the maintenance worker is RaijinNative.exe itself, so there is nothing to copy.
 [string]$MaintenanceDirectory
)
$ErrorActionPreference='Stop'
$OutputDirectory=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory) # .NET calls below do not know PowerShell's folder
if(Test-Path -LiteralPath $OutputDirectory){throw 'Use a fresh run directory; checkpoints are immutable.'}
# Older native checkpoints used the consumer engine. Current native builds have their own pin.
$exeVersion=(Get-Item -LiteralPath $NativeExe).VersionInfo
$wireVersion=[version]::new($exeVersion.FileMajorPart,$exeVersion.FileMinorPart,$exeVersion.FileBuildPart,$exeVersion.FilePrivatePart)
$engineDirectory=$Consumer
if($wireVersion -ge [version]'0.10.87.0'){
 $engineDirectory=Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/binaries'
 $pin=(Get-Content -LiteralPath (Join-Path $engineDirectory native-binaries.json) -Raw|ConvertFrom-Json).'raijin_adblock.dll'
 $digest=(Get-FileHash -LiteralPath (Join-Path $engineDirectory raijin_adblock.dll)).Hash.ToLowerInvariant()
 if($pin -cne $digest){throw 'Native shell engine differs from its pinned SHA-256.'}
}
$cache=$null;$data=$null
if($PublicRuleCache){
 if(!$SupplementIndex){throw 'Matched WPF fixtures require supplemental version metadata.'}
 if((Get-Item -LiteralPath $PublicRuleCache).Length -gt 24MB){throw 'Public cache size bound.'}
 $cache=Get-Content -LiteralPath $PublicRuleCache -Raw|ConvertFrom-Json
 $data=[Convert]::FromBase64String($cache.Rules)
 $hasher=[Security.Cryptography.SHA256]::Create()
 try{$sha=[BitConverter]::ToString($hasher.ComputeHash($data)).Replace('-','')}finally{$hasher.Dispose()}
 $seed=Get-Content (Join-Path $Consumer Assets/UnifiedRules.provenance.json) -Raw|ConvertFrom-Json
 $floor=($seed.sources|Measure-Object -Property version -Minimum).Minimum
 if($cache.Schema -ne 1 -or $data.Length -eq 0 -or $data.Length -gt 16MB -or $sha -ne $cache.Sha256 -or $cache.EasyList -lt $floor -or $cache.EasyPrivacy -lt $floor -or [DateTimeOffset]$cache.CheckedUtc -gt [DateTimeOffset]::UtcNow.AddMinutes(5)){throw 'Public cache integrity/version bound.'}
 $versions=Get-Content -LiteralPath $SupplementIndex -Raw|ConvertFrom-Json
 if(!$versions.PSObject.Properties.Count){throw 'Supplement version metadata missing.'}
}
[void][IO.Directory]::CreateDirectory((Join-Path $OutputDirectory Assets))
# Pinned bundled assets (package-assets.json): the Twitch extension, translation engine scripts and their notices.
$assetRoot=Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/package-assets'
foreach($asset in (Get-Content -LiteralPath (Join-Path $assetRoot package-assets.json) -Raw|ConvertFrom-Json).files){$to=Join-Path $OutputDirectory ('Assets/'+$asset.path);[void][IO.Directory]::CreateDirectory((Split-Path $to));Copy-Item -LiteralPath (Join-Path $assetRoot $asset.path) -Destination $to;if((Get-FileHash -LiteralPath $to).Hash.ToLowerInvariant() -ne $asset.sha256){throw "Pinned package asset changed: $($asset.path)"}}
Copy-Item -LiteralPath $NativeExe -Destination (Join-Path $OutputDirectory RaijinNative.exe)
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/THIRD-PARTY-NOTICES.md') -Destination (Join-Path $OutputDirectory THIRD-PARTY-NOTICES.md)
Copy-Item -LiteralPath (Join-Path $Consumer WebView2Loader.dll) -Destination $OutputDirectory
foreach($file in @('raijin_adblock.dll','native-binaries.json')){Copy-Item -LiteralPath (Join-Path $engineDirectory $file) -Destination $OutputDirectory}
if($cache){
 [IO.File]::WriteAllBytes((Join-Path $OutputDirectory Assets/UnifiedRules.txt),$data)
 @{compiledSha256=$sha;source='Raijin maintenance cache from live public lists in a disposable profile';easyList=$cache.EasyList;easyPrivacy=$cache.EasyPrivacy;checkedUtc=$cache.CheckedUtc}|ConvertTo-Json|Set-Content (Join-Path $OutputDirectory Assets/UnifiedRules.provenance.json)
 $fixture=Join-Path $OutputDirectory PublicRuleFixture
 [void][IO.Directory]::CreateDirectory($fixture)
 Copy-Item -LiteralPath $PublicRuleCache -Destination (Join-Path $fixture public-rules.json)
 Copy-Item -LiteralPath $SupplementIndex -Destination (Join-Path $fixture supplement-index.json)
}else{
 foreach($file in @('UnifiedRules.txt','UnifiedRules.provenance.json')){Copy-Item -LiteralPath (Join-Path $Consumer "Assets/$file") -Destination (Join-Path $OutputDirectory Assets)}
}
if($MaintenanceDirectory){Write-Warning '-MaintenanceDirectory is obsolete: the maintenance worker is built into RaijinNative.exe (ADR 0056); nothing was copied.'}
@{nativeSha256=(Get-FileHash (Join-Path $OutputDirectory RaijinNative.exe)).Hash;engineSha256=(Get-FileHash (Join-Path $OutputDirectory raijin_adblock.dll)).Hash;rulesSha256=(Get-FileHash (Join-Path $OutputDirectory Assets/UnifiedRules.txt)).Hash;rulesBytes=(Get-Item (Join-Path $OutputDirectory Assets/UnifiedRules.txt)).Length;maintainedPublicFixture=[bool]$cache;maintenance='built into RaijinNative.exe (--maintenance)'}|ConvertTo-Json|Set-Content (Join-Path $OutputDirectory run-inputs.json)
Get-Content (Join-Path $OutputDirectory run-inputs.json)
