[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-startup-'+[guid]::NewGuid().ToString('N'))
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
try{foreach($private in @($false,$true)){foreach($run in 1..3){
 $data=Join-Path $root ("$private-$run");[void][IO.Directory]::CreateDirectory($data)
 $args=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($private){$args+='--private'}
 $p=Start-Process $NativeExe -ArgumentList $args -PassThru
 for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){if($p.HasExited){break};Start-Sleep -Milliseconds 200}
 $ready=Test-Path (Join-Path $data profile-checks.txt)
 $checks.Add(@{name="engine starts after visible first paint ($private/$run)";success=$ready});if(!$ready){throw 'Startup never reached verified controller creation.'}
 $record=Get-Content (Join-Path $data profile-checks.txt) -Raw;$expected=if($private){'private=true;profile=RaijinPrivate;passwords=false;autofill=false;tracking=3'}else{'private=false;profile=Default;passwords=true;autofill=true;tracking=2'}
 $ok=$record.Contains($expected);$checks.Add(@{name="actual profile guards ($private/$run)";success=$ok});if(!$ok){throw 'Wrong profile settings.'}
 $committed=$false;for($i=0;$i -lt 100;$i++){
  $command=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($command,'state')
  Start-Sleep -Milliseconds 350
  if((Test-Path (Join-Path $data native-state.txt)) -and (Get-Content (Join-Path $data native-state.txt) -Raw) -match 'document=[1-9][0-9]*;'){$committed=$true;break}
 }
 $checks.Add(@{name="protected document commits ($private/$run)";success=$committed});if(!$committed){throw 'Controller exists but initial protected document never commits.'}
 [IO.File]::WriteAllText((Join-Path $data ('native-commands-'+$p.Id+'.txt')),'exit')
 $closed=$p.WaitForExit(5000);$checks.Add(@{name="normal exit ($private/$run)";success=$closed});if(!$closed){throw 'Host failed to exit.'};$p=$null
}}}catch{$failure=$_.Exception.Message;throw}finally{
 if($p){Stop-NativeFixture $p $data}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Six fresh disposable normal/private visible-window starts; actual controller profile readbacks and normal exit. No benchmark, UI input or visual/parity qualification.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
