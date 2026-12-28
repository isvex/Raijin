[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$SourceDirectory,
 [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$Version,
 [Parameter(Mandatory)][ValidateRange(1,2147483647)][long]$Sequence,
 [Parameter(Mandatory)][string]$OutputDirectory,
 [ValidateRange(1,365)][int]$ValidDays=180,
 [switch]$PrepareConsumer
)
# Native update package (ADR 0053): Raijin-<v>-win-x64.zip of a prepared native folder (RaijinNative.exe at its root;
# QA evidence and update work folders excluded) plus the UNSIGNED manifest payload raijin-update.payload.json that the
# native updater accepts once signed into raijin-update.json {payload, signature}. Signing and publishing are separate,
# owner-approved steps; this script never reads keys and publishes nothing.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
$src=[IO.Path]::GetFullPath($SourceDirectory).TrimEnd('\');$dest=[IO.Path]::GetFullPath($OutputDirectory).TrimEnd('\')
function Plain($path){for($p=$path;$p;$p=[IO.Path]::GetDirectoryName($p)){if((Test-Path -LiteralPath $p) -and ((Get-Item -LiteralPath $p -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Links/junctions are not package inputs.'}}}
Plain $src;Plain $dest
if($dest.Equals($src,[StringComparison]::OrdinalIgnoreCase) -or $dest.StartsWith($src+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Output must be outside the source directory.'}
if($Version -notmatch '^(0|[1-9][0-9]{0,4})(\.(0|[1-9][0-9]{0,4})){3}$' -or @($Version.Split('.')|Where-Object {[int]$_ -gt 65535}).Count){throw 'Canonical four-part version required.'}
$rootFiles=@('RaijinNative.exe','WebView2Loader.dll','raijin_adblock.dll','native-binaries.json','THIRD-PARTY-NOTICES.md') # No helper or runtime: the maintenance worker is RaijinNative.exe itself (ADR 0056)
foreach($file in $rootFiles+@('Assets/UnifiedRules.txt','Assets/UnifiedRules.provenance.json')){if(!(Test-Path -LiteralPath (Join-Path $src $file) -PathType Leaf)){throw "Required native package input missing: $file"}}
if((Get-Item -LiteralPath (Join-Path $src THIRD-PARTY-NOTICES.md)).Length -eq 0){throw 'Native third-party notices must not be empty.'}
# Bundled package assets (Twitch extension, translation engine, their notices): every pinned file must be present unchanged under Assets/.
$assetManifest=Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/package-assets/package-assets.json') -Raw|ConvertFrom-Json
foreach($asset in $assetManifest.files){$p=Join-Path $src ('Assets/'+$asset.path);if(!(Test-Path -LiteralPath $p -PathType Leaf)){throw "Required native package asset missing: Assets/$($asset.path)"};if((Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash.ToLowerInvariant() -ne $asset.sha256){throw "Native package asset differs from its pinned bytes: Assets/$($asset.path)"}}
$files=[Collections.Generic.List[object]]::new();$pending=[Collections.Generic.Stack[string]]::new();$pending.Push($src);$total=0L
while($pending.Count){$dir=$pending.Pop();foreach($f in Get-ChildItem -LiteralPath $dir -Force){
 $rel=$f.FullName.Substring($src.Length+1).Replace('\','/');$top=($rel -split '/')[0]
 if($top -like 'verification*' -or $top -like '.raijin-update*' -or $top -in @('PublicRuleFixture','Updates','.raijin-files','run-inputs.json','regression-summary.txt')){continue}
 if($f.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Links/junctions are not package inputs.'}
 if(($rel -notin $rootFiles) -and $top -ne 'Assets'){throw "Unexpected native package input: $rel"}
 if($rel -notmatch '^[A-Za-z0-9_. -]+(/[A-Za-z0-9_. -]+)*$' -or @($rel.Split('/')|Where-Object {$_ -in '.','..' -or $_.EndsWith('.') -or $_.EndsWith(' ') -or $_.StartsWith(' ') -or ($_ -split '\.')[0] -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])$'}).Count){throw 'Unsafe Windows package path.'}
 if($f.PSIsContainer){$pending.Push($f.FullName);continue}
 if($f.Extension -in '.key','.pem','.pfx','.p12'){throw 'Private-key containers are not package inputs.'}
 $total+=$f.Length;if($total -gt 512MB -or $files.Count -ge 20000){throw 'Native archive expansion bound.'}
 $files.Add(@{path=$f.FullName;name=$rel})
}}
if(Test-Path -LiteralPath $dest){throw 'Use a fresh output directory.'};[void][IO.Directory]::CreateDirectory($dest)
$name="Raijin-$Version-win-x64.zip";$zip=Join-Path ([IO.Path]::GetFullPath($OutputDirectory)) $name
$archive=[IO.Compression.ZipFile]::Open($zip,'Create')
try{
 foreach($f in $files|Sort-Object name){
  [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$f.path,$f.name,[IO.Compression.CompressionLevel]::Optimal)
 }
}finally{$archive.Dispose()}
$size=(Get-Item $zip).Length;if($size -gt 256MB){throw 'The package exceeds 256 MB.'}
$sha=(Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant();$now=[DateTime]::UtcNow
$payload="{`n  `"schema`": 1,`n  `"product`": `"RaijinNative`",`n  `"channel`": `"stable`",`n  `"architecture`": `"win-x64`",`n  `"version`": `"$Version`",`n  `"minimumUpdater`": 1,`n  `"repository`": `"isvex/Raijin`",`n  `"tag`": `"native-v$Version`",`n  `"package`": `"$name`",`n  `"sha256`": `"$sha`",`n  `"size`": $size,`n  `"sequence`": $Sequence,`n  `"issuedUtc`": `"$($now.ToString("yyyy-MM-ddTHH:mm:ss'+00:00'"))`",`n  `"expiresUtc`": `"$($now.AddDays($ValidDays).ToString("yyyy-MM-ddTHH:mm:ss'+00:00'"))`",`n  `"minimumWindowsBuild`": 19045,`n  `"minimumWebView2Major`": 155`n}"
[IO.File]::WriteAllText((Join-Path $OutputDirectory raijin-update.payload.json),$payload,[Text.UTF8Encoding]::new($false))
$consumer=$null
if($PrepareConsumer){$consumer=Join-Path $dest consumer;[IO.Compression.ZipFile]::ExtractToDirectory($zip,$consumer)} # Only our newly built, path-checked archive into this fresh output.
[pscustomobject]@{package=$zip;size=$size;sha256=$sha;payload=(Join-Path $OutputDirectory raijin-update.payload.json);tag="native-v$Version";consumer=$consumer}
