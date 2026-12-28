[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Explicit --data-dir handling (cli.rs). Every malformed launch runs in a disposable working directory with --test-open-file (no message
# box) and must exit 2 at once, writing nothing into the working directory or the personal profile. Arguments are passed with Start-Process
# as a literal command line so an explicit empty value ("") reaches the program (PowerShell's & operator drops empty arguments).
# A valid absolute folder with spaces must still start a working browser in Normal and InPrivate. The omitted option (ordinary profile)
# is covered by cli::tests only, so this script never starts the personal profile.
# Order matters: the first case (explicit empty, in a disposable folder) fails first on a build without the fix, which stops the script
# before the missing-value case, which an old build would open in the personal profile.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$checks=[Collections.Generic.List[object]]::new();$failure=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$owned=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'RaijinDevTests'))
function New-Owned($tag){$d=[IO.Path]::GetFullPath((Join-Path $owned ("native-datadir-$tag-"+[guid]::NewGuid().ToString('N').Substring(0,8))));if(!$d.StartsWith($owned+'\')){throw "not owned: $d"};[void][IO.Directory]::CreateDirectory($d);$d}
$personal=Join-Path $env:LOCALAPPDATA 'Raijin Native'
function Personal{if(Test-Path $personal){@(Get-ChildItem $personal -Force|ForEach-Object{"$($_.Name)|$($_.LastWriteTimeUtc.Ticks)"}) -join ';'}else{'absent'}}
function Run($argLine,$cwd,[int]$sec=15){$p=Start-Process $NativeExe -ArgumentList $argLine -WorkingDirectory $cwd -PassThru -WindowStyle Hidden;$done=$p.WaitForExit($sec*1000);if(!$done){foreach($i in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $i -Force -ErrorAction SilentlyContinue}};[pscustomobject]@{exited=$done;code=$(if($done){$p.ExitCode}else{$null})}}
try{
 $before=Personal
 $cases=[ordered]@{
  'explicit empty value'='--data-dir "" --test-open-file'
  'blank value'='--data-dir "   " --test-open-file'
  'missing value (last argument)'='--test-open-file --data-dir'
  'option instead of a folder'='--data-dir --test-open-file'
  'relative folder'='--data-dir relative-profile --test-open-file'
  'update step with an empty value'='--apply-update --app-dir C:\nonexistent --data-dir "" --test-open-file'
  'background update with an empty value'='--background-update --data-dir "" --test-open-file'}
 foreach($k in $cases.Keys){$cwd=New-Owned 'cwd';$r=Run $cases[$k] $cwd;$files=@(Get-ChildItem $cwd -Recurse -Force)
  Check "$k is refused at once with exit 2 and nothing written to the working directory" ($r.exited -and $r.code -eq 2 -and $files.Count -eq 0) "exited=$($r.exited) code=$($r.code) files=$($files.Count) args=$($cases[$k])"}
 Check 'the personal profile was not touched by any malformed launch' ((Personal) -eq $before) 'top-level names and write times unchanged'
 foreach($mode in 'normal','inprivate'){
  $data=Join-Path (New-Owned 'valid') 'Profile With Spaces';$cwd=New-Owned 'cwd'
  $extra=if($mode -eq 'inprivate'){' --inprivate'}else{''}
  $p=Start-Process $NativeExe -ArgumentList ('--data-dir "'+$data+'" --test-open-file --test-eager-home'+$extra) -WorkingDirectory $cwd -PassThru
  for($i=0;$i -lt 200 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 50};Start-Sleep 2
  $f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,'state');for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50}
  $state=Join-Path $data native-state.txt;$tabs=if(Test-Path $state){@([IO.File]::ReadAllLines($state)|Where-Object{$_ -like 'tab=*'}).Count}else{0}
  $prefs=Join-Path $data native-preferences-state.txt;$private=if(Test-Path $prefs){[IO.File]::ReadAllText($prefs) -match 'private=true'}else{$null}
  Check "$mode`: a valid absolute folder with spaces starts a working browser there" (!$p.HasExited -and (Test-Path (Join-Path $data security-checks.txt)) -and $tabs -ge 1) "running=$(!$p.HasExited) tabs=$tabs"
  Check "$mode`: the window is $(if($mode -eq 'inprivate'){'private'}else{'normal'}) and nothing was written to the working directory" ($private -eq ($mode -eq 'inprivate') -and @(Get-ChildItem $cwd -Recurse -Force).Count -eq 0) "private=$private"
  Stop-NativeFixture $p $data;[void]$p.WaitForExit(10000)
 }
 Check 'the personal profile is still untouched after the valid launches' ((Personal) -eq $before) 'unchanged'
}catch{$failure=$_.Exception.Message;Write-Warning $failure}finally{
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Disposable working directories and owned profiles under RaijinDevTests; the personal profile is only inspected (names and write times), never started.'}|ConvertTo-Json -Depth 4|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success -AutoSize|Out-String -Width 200
