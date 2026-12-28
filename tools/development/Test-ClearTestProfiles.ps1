# Checks Clear-TestProfiles.ps1 in its own folder under RaijinDevTests: what it deletes, what it must keep, links, open files and limits.
[CmdletBinding()]param([string]$Output)
$ErrorActionPreference='Stop'
$sweep=Join-Path $PSScriptRoot 'Clear-TestProfiles.ps1';$base=Join-Path $env:LOCALAPPDATA ('RaijinDevTests\sweeptest-'+[guid]::NewGuid().ToString('N'))
$root=Join-Path $base 'root';$outside=Join-Path $base 'outside';[void][IO.Directory]::CreateDirectory($root);[void][IO.Directory]::CreateDirectory($outside);[IO.File]::WriteAllText("$outside\keep.txt",'x')
$checks=New-Object Collections.Generic.List[object];$failure=$null
function Check($name,$ok){$checks.Add([pscustomobject]@{name=$name;success=[bool]$ok});"{0} {1}" -f $(if($ok){'PASS'}else{'FAIL'}),$name}
function New-Profile($name,[int]$ageHours=12){$p=Join-Path $root $name;[void][IO.Directory]::CreateDirectory("$p\Default\Cache");[IO.File]::WriteAllText("$p\Default\Cache\data","x");$t=(Get-Date).AddHours(-$ageHours)
 [IO.Directory]::SetLastWriteTime("$p\Default\Cache",$t);[IO.Directory]::SetLastWriteTime("$p\Default",$t);[IO.Directory]::SetCreationTime($p,$t);[IO.Directory]::SetLastWriteTime($p,$t);$p}
function Has($p){[IO.Directory]::Exists($p)}
$open=$null;$sleeper=$null
try{
 $guid=New-Profile ('native-tabs-'+[guid]::NewGuid().ToString('N'));$short=New-Profile 'motion-clicks-1a2b3c';$middle=New-Profile ('wc-'+[guid]::NewGuid().ToString('N')+'-fx');$unit=New-Profile 'native-session-unit-10124-1796940990346432300-4'
 $half=New-Profile '.deleting-native-old-1a2b3c4d' 0
 $readonly=New-Profile 'native-readonly-1a2b3c4d';[IO.File]::SetAttributes("$readonly\Default\Cache\data",'ReadOnly')
 $deep=New-Profile 'native-deep-1a2b3c4d';$long="\\?\$deep\"+(('d'*60+'\')*5);& cmd.exe /d /c "md `"$long`"";$deepMade=Has ("$deep\"+'d'*60)
 if($deepMade){[IO.Directory]::SetLastWriteTime("$deep\"+'d'*60,(Get-Date).AddHours(-12))};[IO.Directory]::SetLastWriteTime($deep,(Get-Date).AddHours(-12))
 $linked=New-Profile 'native-linked-1a2b3c4d';& cmd.exe /d /c "mklink /J `"$linked\Default\out`" `"$outside`"" | Out-Null;[IO.Directory]::SetLastWriteTime("$linked\Default",(Get-Date).AddHours(-12))
 $fixed=New-Profile 'icloud-autofill';$template=New-Profile 'brave-ubo-template';$dated=New-Profile 'lists-20261110';$versioned=New-Profile 'ubol-lite-2026.1110.1816'
 $fresh=New-Profile 'native-fresh-1a2b3c4d' 1
 $touched=New-Profile 'native-touched-1a2b3c4d';[IO.File]::WriteAllText("$touched\native-session.v1",'x');[IO.Directory]::SetLastWriteTime($touched,(Get-Date).AddHours(-12))
 $busy=New-Profile 'native-busy-1a2b3c4d';$open=[IO.File]::Open("$busy\Default\Cache\data",'Open','Read','Read')
 $named=New-Profile 'native-named-1a2b3c4d';$sleeper=Start-Process powershell.exe -ArgumentList '-NoProfile','-Command',('"Start-Sleep 120 # '+$named+'"') -WindowStyle Hidden -PassThru;Start-Sleep 1
 [IO.File]::WriteAllText("$root\loose.txt",'x')
 $r=& $sweep -Root $root
 Check 'generated names are deleted' (!(Has $guid) -and !(Has $short) -and !(Has $middle) -and !(Has $unit))
 Check 'an interrupted deletion is finished' (!(Has $half))
 Check 'read-only files are deleted' (!(Has $readonly))
 Check 'paths over 260 characters are deleted' ($deepMade -and !(Has $deep))
 Check 'a link is removed without touching its target' (!(Has $linked) -and [IO.File]::Exists("$outside\keep.txt"))
 Check 'fixed, dated and versioned names stay' ((Has $fixed) -and (Has $template) -and (Has $dated) -and (Has $versioned))
 Check 'recent and recently written profiles stay' ((Has $fresh) -and (Has $touched))
 Check 'a profile with an open file stays whole' ((Has $busy) -and [IO.File]::Exists("$busy\Default\Cache\data"))
 Check 'a profile named by a running process stays' (Has $named)
 Check 'loose files stay' ([IO.File]::Exists("$root\loose.txt"))
 Check "counts are reported ($($r.deleted) deleted, $($r.inUse) in use, $($r.left) left)" ($r.deleted -eq 8 -and $r.inUse -eq 2 -and $r.left -eq 0)
 $due=New-Profile 'native-due-1a2b3c4d';[void](& $sweep -Root $root -IfDue);Check '-IfDue skips a sweep within 30 minutes' (Has $due)
 [IO.File]::SetLastWriteTimeUtc("$root\.last-sweep",[DateTime]::UtcNow.AddHours(-1));[void](& $sweep -Root $root -IfDue);Check '-IfDue sweeps again later' (!(Has $due))
 $before=New-Profile 'native-before-1a2b3c4d' 5;$during=New-Profile 'native-during-1a2b3c4d' 1;[void](& $sweep -Root $root -IdleMinutes 10 -CreatedAfter (Get-Date).AddHours(-2))
 Check '-CreatedAfter deletes only that run' ((Has $before) -and !(Has $during))
 $refused=$false;try{[void](& $sweep -Root $env:LOCALAPPDATA)}catch{$refused=$true};Check 'a folder outside RaijinDevTests is refused' $refused
}catch{$failure=$_.Exception.Message;"FAIL $failure"}
finally{if($open){$open.Dispose()};if($sleeper -and !$sleeper.HasExited){Stop-Process -Id $sleeper.Id -Force;$sleeper.WaitForExit()};& cmd.exe /d /c "rd /s /q `"\\?\$base`""}
if(Test-Path -LiteralPath $base){$failure='The check left its own folder behind.'}
if($Output){[IO.File]::WriteAllText([IO.Path]::GetFullPath($Output),([pscustomobject]@{checks=$checks;failure=$failure}|ConvertTo-Json -Depth 4))}
$bad=@($checks|Where-Object {!$_.success}).Count;"{0} pass / {1} fail; failure={2}" -f ($checks.Count-$bad),$bad,$failure
if($bad -or $failure){exit 1}
