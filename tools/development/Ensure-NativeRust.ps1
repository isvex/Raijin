[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=Join-Path $env:USERPROFILE '.cache/raijin-toolchains/rust-1.100.1-gnu'
[void][IO.Directory]::CreateDirectory($root)
$packages=@(
 @('rustc','d22d212fae56034ed225dc690816add8c5c66e79ef9b1bf2099487abec7a7e35'),
 @('cargo','bd14749fe374b07fec634468ca97030abe0fbe881ac5bbee4b526ece1a17d09c'),
 @('rust-std','3a0f58898d137dd68c8cfc3533989914420d7f4135cde62fbefec2d9a83058d6'),
 @('rust-mingw','57952de9d26e918229a67875aac81729e18932592af6c21a2de1224594da63a6')
)
foreach($pair in $packages){
 $name=$pair[0]+'-1.100.1-x86_64-pc-windows-gnu';$archive=Join-Path $root ($name+'.tar.xz');$stamp=Join-Path $root ($name+'.complete')
 if(-not(Test-Path -LiteralPath $archive)){Write-Host ('Downloading pinned '+$pair[0]);Invoke-WebRequest ('https://static.rust-lang.org/dist/2026-11-27/'+$name+'.tar.xz') -OutFile $archive}
 if((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pair[1]){throw ('Tool archive hash mismatch: '+$name)}
 if(-not(Test-Path -LiteralPath $stamp)){
  & tar.exe -xf $archive -C $root;if($LASTEXITCODE -ne 0){throw 'Rust component extraction failed'}
  $component=Join-Path $root $name;$members=Get-Content -LiteralPath (Join-Path $component components)
  foreach($member in $members){foreach($item in Get-ChildItem -LiteralPath (Join-Path $component $member)){Copy-Item -LiteralPath $item.FullName -Destination $root -Recurse -Force}}
  [IO.File]::WriteAllText($stamp,$pair[1])
 }
}
$rustc=Join-Path $root bin/rustc.exe;$cargo=Join-Path $root bin/cargo.exe
$version=& $rustc --version;if($LASTEXITCODE -ne 0 -or $version -notmatch '^rustc 1\.100\.1 '){throw 'Pinned rustc unavailable'}
[pscustomobject]@{root=$root;rustc=$rustc;cargo=$cargo;version=$version;target='x86_64-pc-windows-gnu'}
