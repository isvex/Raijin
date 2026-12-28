[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native bundled Twitch extension (0.9.51+): registered on a fresh normal profile from the pinned TTV-AB.zip; every
# extracted file equals .NET's own extraction of that archive (checks Raijin's inflate); cannot be removed; turning it
# off survives a restart; a tampered archive is refused before extraction. Owned windows/data only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Ext($o){Cmd $o 'state';$l=@(Get-Content (Join-Path $o.data native-extensions-state.txt));@{status=($l[0] -replace '^status=','');exts=@($l|?{$_ -match '^ext='}|%{Parse $_})}}
function Wait-Ext($o,$cond){for($i=0;$i -lt 60;$i++){$e=Ext $o;if(& $cond $e){return $e};Start-Sleep -Milliseconds 250};Ext $o}
function Start-Owned($exe,$data){[void][IO.Directory]::CreateDirectory($data);$p=Start-Process $exe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$o=@{p=$p;data=$data};$running.Add($o);for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;break}catch{}};Start-Sleep 2;$o}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-bundled-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
try{
 $archive=Join-Path (Split-Path $NativeExe) 'Assets\TTV-AB.zip'
 $data=Join-Path $work 'data';$o=Start-Owned $NativeExe $data
 $e=Wait-Ext $o {param($x) $x.exts.Count -ge 1}
 $folder=Join-Path $data 'Extensions\builtin-ttv-26.0.0'
 Check 'the bundled Twitch extension is registered and on in a fresh profile' ($e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'true' -and (Test-Path (Join-Path $folder manifest.json))) "count=$($e.exts.Count) status=$($e.status)"
 $ref=Join-Path $work 'reference';[IO.Compression.ZipFile]::ExtractToDirectory($archive,$ref);$top=if(Test-Path (Join-Path $ref manifest.json)){$ref}else{(Get-ChildItem $ref -Directory)[0].FullName}
 $a=@(Get-ChildItem $top -Recurse -File|%{($_.FullName.Substring($top.Length))+'='+(Get-FileHash $_.FullName).Hash}|Sort-Object);$b=@(Get-ChildItem $folder -Recurse -File|%{($_.FullName.Substring($folder.Length))+'='+(Get-FileHash $_.FullName).Hash}|Sort-Object)
 Check 'every extracted file matches the archive byte for byte' ($a.Count -gt 5 -and ($a -join "`n") -eq ($b -join "`n")) "files=$($a.Count)/$($b.Count)"
 Cmd $o 'ext-remove:0';$e=Ext $o
 Check 'the bundled extension cannot be removed' ($e.status -eq 'Bundled extensions can be paused with their toggle.' -and $e.exts.Count -eq 1) $e.status
 Cmd $o 'ext-enable:0:0';$e=Wait-Ext $o {param($x) $x.exts[0].enabled -eq 'false'}
 Stop-Owned $o;$o=Start-Owned $NativeExe $data;$e=Wait-Ext $o {param($x) $x.exts.Count -ge 1};Start-Sleep 2;$e=Ext $o
 Check 'turning it off survives a restart' ($e.exts.Count -eq 1 -and $e.exts[0].enabled -eq 'false') "enabled=$($e.exts[0].enabled)"
 Stop-Owned $o
 # A tampered copy of the package: one byte changed in the archive.
 $pkg=Join-Path $work 'tampered-pkg';[void][IO.Directory]::CreateDirectory((Join-Path $pkg Assets))
 foreach($n in 'WebView2Loader.dll','RaijinNative.exe'){if(Test-Path (Join-Path (Split-Path $NativeExe) $n)){Copy-Item (Join-Path (Split-Path $NativeExe) $n) $pkg}}
 Get-ChildItem (Split-Path $NativeExe) -File | ?{$_.Extension -in '.dll','.json'} | Copy-Item -Destination $pkg -ErrorAction SilentlyContinue
 Copy-Item (Join-Path (Split-Path $NativeExe) 'Assets\*') (Join-Path $pkg Assets) -Recurse
 $bytes=[IO.File]::ReadAllBytes($archive);$bytes[1000]=$bytes[1000] -bxor 0xFF;[IO.File]::WriteAllBytes((Join-Path $pkg 'Assets\TTV-AB.zip'),$bytes)
 $o=Start-Owned (Join-Path $pkg 'RaijinNative.exe') (Join-Path $work 'data2');Start-Sleep 3;$e=Ext $o
 Check 'a tampered bundled archive is refused before extraction' ($e.status -like '*failed its integrity check*' -and $e.exts.Count -eq 0 -and !(Test-Path (Join-Path $work 'data2\Extensions\builtin-ttv-26.0.0'))) $e.status
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows/data. Twitch blocking on twitch.tv is not exercised (no external traffic); the extension is checked as registered, intact and enabled/disabled.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
