[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$root=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-window-modes-'+[guid]::NewGuid().ToString('N'))
$checks=[Collections.Generic.List[object]]::new()
$failure=$null
function Owned-Processes {Get-CimInstance Win32_Process|Where-Object {$_.Name -eq 'RaijinNative.exe' -and $_.CommandLine -and $_.CommandLine.Contains($root)}}
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Open-WindowWithKey($parent,$keys){
 $h=Wait-Window $parent
 $before=@(Owned-Processes|Select-Object -ExpandProperty ProcessId)
 Use-Foreground $parent $h
 if([W.U]::GetForegroundWindow() -ne $h){throw 'Test window lost foreground; nothing typed.'}
 [Windows.Forms.SendKeys]::SendWait($keys)
 $child=$null
 for($i=0;$i -lt 40 -and !$child;$i++){Start-Sleep -Milliseconds 250;$child=Owned-Processes|Where-Object {$_.ProcessId -notin $before -and $_.ParentProcessId -eq $parent.Id}|Select-Object -First 1}
 if(!$child){throw 'Window shortcut did not create a child window.'}
 $p=Get-Process -Id $child.ProcessId
 [void](Wait-Window $p);Start-Sleep -Seconds 3;$p.Refresh()
 [pscustomobject]@{process=$p;command=$child.CommandLine}
}
try{
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$root+'"'),'--disable-password-saving','--disable-autofill','--strict-tracking','--test-open-file','--test-eager-home') -PassThru
 [void](Wait-Window $p);Start-Sleep -Seconds 3;$p.Refresh()
 Check 'initial window is normal' (!$p.MainWindowTitle.EndsWith(' Private')) 'normal indicator'
 $private=Open-WindowWithKey $p '^+n'
 Check 'Ctrl+Shift+N opens a private window' ($private.process.MainWindowTitle.EndsWith(' Private') -and $private.command.Contains('--private')) 'real child process and visible InPrivate indicator'
 Check 'private child inherits explicit credential/tracking choices' ($private.command.Contains('--disable-password-saving') -and $private.command.Contains('--disable-autofill') -and $private.command.Contains('--strict-tracking')) 'command arguments only; no credential data'
 $normal=Open-WindowWithKey $private.process '^n'
 Check 'Ctrl+N from private opens a normal window' (!$normal.process.MainWindowTitle.EndsWith(' Private') -and !$normal.command.Contains('--private') -and !$normal.command.Contains('--inprivate')) 'real normal child'
 # Current design (main.rs window_args): a private window passes no credential/tracking overrides, so a normal window opened from it reads the saved normal preferences and never inherits private or command-line choices.
 Check 'normal child opened from a private window reads saved normal preferences (no private choices forwarded)' ($normal.command.Contains('--data-dir') -and -not $normal.command.Contains('--disable-password-saving') -and -not $normal.command.Contains('--disable-autofill') -and -not $normal.command.Contains('--strict-tracking')) 'private temporary choices never become normal overrides'
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($owned in @(Owned-Processes)){
  $p=Get-Process -Id $owned.ProcessId -ErrorAction SilentlyContinue
  if($p -and !$p.HasExited){[void]$p.CloseMainWindow();if(!$p.WaitForExit(10000)){foreach($child in (Tree $p.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}}
 }
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;completed=(!$failure -and $checks.Count -eq 5);error=$failure;checks=$checks.ToArray();scope='Actual native keyboard shortcuts only in verified foreground owned test windows, child-process mode arguments and visible indicators. Profile/credential readback and storage semantics are qualified separately in Test-NativeShellProfiles. No personal installation/profile used.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
