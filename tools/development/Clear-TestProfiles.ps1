# Deletes disposable test profiles under %LOCALAPPDATA%\RaijinDevTests that finished tests left behind (213 GB on 2026-12-09, about
# 400 GB on 2026-12-22). BrowserHarness.ps1 runs it when a suite starts, Run-NativeShellRegressions.ps1 before and after a full run.
# Only folders with a generated name (random or process-number suffix) go, only after -IdleMinutes without a change, and never while a
# process names the folder or holds a file in it. Folders with a fixed name (icloud-autofill, brave-ubo-template, ...) and loose files stay.
# Usage: Clear-TestProfiles.ps1 [-IdleMinutes 360] [-CreatedAfter <time>] [-MaxSeconds 0 (no limit)] [-IfDue: at most every 30 minutes]
[CmdletBinding()]
param([ValidateRange(0,100000)][int]$IdleMinutes=360,[datetime]$CreatedAfter=[datetime]::MinValue,[ValidateRange(0,86400)][int]$MaxSeconds=0,[switch]$IfDue,[string]$Root)
$ErrorActionPreference='Stop'
$owned=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'RaijinDevTests'))
$Root=if($Root){[IO.Path]::GetFullPath($Root).TrimEnd('\')}else{$owned}
if($Root -ne $owned -and !$Root.StartsWith($owned+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Only the owned test folder may be cleaned.'}
$result=[pscustomobject]@{deleted=0;inUse=0;left=0}
if(!(Test-Path -LiteralPath $Root)){return $result}
$link=[IO.FileAttributes]::ReparsePoint
if((Get-Item -LiteralPath $Root -Force).Attributes -band $link){throw 'The test folder is a link; nothing was deleted.'}
$stamp=Join-Path $Root '.last-sweep'
if($IfDue -and [IO.File]::Exists($stamp) -and [IO.File]::GetLastWriteTimeUtc($stamp) -gt [DateTime]::UtcNow.AddMinutes(-30)){return $result}
# One sweep at a time: parallel suites skip it instead of waiting.
$mutex=New-Object Threading.Mutex($false,'Local\RaijinTestProfileSweep');$have=$false
try{
 try{$have=$mutex.WaitOne(0)}catch [Threading.AbandonedMutexException]{$have=$true}
 if(!$have){return $result}
 $clock=[Diagnostics.Stopwatch]::StartNew();$cutoff=(Get-Date).AddMinutes(-$IdleMinutes)
 # A sweep that was cut short leaves '.deleting-' folders; they are always finished first.
 $generated='^\.deleting-|-[0-9a-f]{6,32}$|[0-9a-f]{32}|-\d+-\d+(-\d+)?$|-unit-\d+$';$dated='-20\d{6}$'
 $candidates=foreach($d in (New-Object IO.DirectoryInfo $Root).EnumerateDirectories()){
  if($d.Name -cnotmatch $generated -or $d.Name -match $dated -or $d.Name -notmatch '^[A-Za-z0-9._-]+$' -or ($d.Attributes -band $link)){continue}
  if($d.Name -like '.deleting-*'){$d;continue}
  if($d.CreationTime -lt $CreatedAfter -or $d.LastWriteTime -gt $cutoff){continue}
  $recent=$false;try{foreach($e in $d.EnumerateFileSystemInfos()){if($e.LastWriteTime -gt $cutoff){$recent=$true;break}}}catch{$recent=$true}
  if(!$recent){$d}}
 $candidates=@($candidates|Where-Object {$_});if(!$candidates.Count){[IO.File]::WriteAllText($stamp,'');return $result}
 $lines=(@(Get-CimInstance Win32_Process|ForEach-Object {[string]$_.CommandLine}) -join "`n").ToLowerInvariant()
 $pool=[RunspaceFactory]::CreateRunspacePool(1,8);$pool.Open();$jobs=New-Object Collections.Generic.List[object];$capped=$false
 # Renaming first fails while any file inside is open, so a profile in use is left whole. rd deletes links themselves, never their targets.
 $work={param($path,$gone)
  if($path -ne $gone){try{[IO.Directory]::Move($path,$gone)}catch{return 'inUse'}}
  & "$env:SystemRoot\System32\cmd.exe" /d /c "rd /s /q `"\\?\$gone`"" 2>&1|Out-Null
  if([IO.Directory]::Exists($gone)){'left'}else{'deleted'}}
 $next=0
 while($next -lt $candidates.Count -or $jobs.Count){
  if($MaxSeconds -and $clock.Elapsed.TotalSeconds -ge $MaxSeconds -and $next -lt $candidates.Count){$capped=$true;$result.left+=$candidates.Count-$next;$next=$candidates.Count}
  while($next -lt $candidates.Count -and $jobs.Count -lt 8){
   $d=$candidates[$next];$next++
   if($lines.Contains($d.Name.ToLowerInvariant())){$result.inUse++;continue}
   $gone=if($d.Name -like '.deleting-*'){$d.FullName}else{Join-Path $Root ('.deleting-'+$d.Name)}
   $ps=[PowerShell]::Create();$ps.RunspacePool=$pool;[void]$ps.AddScript($work).AddArgument($d.FullName).AddArgument($gone)
   $jobs.Add([pscustomobject]@{ps=$ps;handle=$ps.BeginInvoke()})}
  foreach($j in @($jobs|Where-Object {$_.handle.IsCompleted})){
   $state=[string](@($j.ps.EndInvoke($j.handle))|Select-Object -Last 1);$j.ps.Dispose();[void]$jobs.Remove($j);if($state){$result.$state++}else{$result.left++}}
  if($jobs.Count){Start-Sleep -Milliseconds 20}}
 $pool.Dispose();if(!$capped){[IO.File]::WriteAllText($stamp,'')}
 $result
}finally{if($have){$mutex.ReleaseMutex()};$mutex.Dispose()}
