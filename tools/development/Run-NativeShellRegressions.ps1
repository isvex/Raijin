# Runs every native browser suite (plus Translate; the two ~40 min discard timing suites run unless -SkipLongRules) against .artifacts/native-shell-<Version>-qa1 and writes regression-summary.txt there. Usage: -Version 0.9.60
param([ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,[ValidatePattern('^qa[0-9]+$')][string]$QaTag='qa1',[ValidatePattern('^verification(-[A-Za-z0-9_-]+)?$')][string]$ResultsName='verification',[string]$FaultExe,[switch]$SkipLongRules,[ValidateRange(1,8)][int]$Lanes=6,[string[]]$Only,[switch]$RerunFailed)
# -Only Tag[,Tag]: run just these suites (tags as in the summary, e.g. Pdf-private, Translate). -RerunFailed: run just the suites that
# failed in the newest earlier verification folder of this QA build. Both write 'PARTIAL' to the summary: after a fix they confirm it
# quickly, but a release still needs one full run.
$root=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$qa="$root\.artifacts\native-shell-$Version-$QaTag"; $exe="$qa\RaijinNative.exe"; $td="$root\tools\development"
$verification=Join-Path $qa $ResultsName; if(Test-Path $verification){throw 'Use a fresh verification directory; preserve prior evidence.'}
# Earlier runs (newest first) feed -RerunFailed (same QA build) and the longest-first lane order (any build); read before this run's folder exists.
$earlier=@(Get-ChildItem "$root\.artifacts\native-shell-*-qa*\verification*" -Directory -ErrorAction SilentlyContinue | ?{Test-Path (Join-Path $_.FullName summary.txt)} | Sort-Object LastWriteTime -Descending)
if($RerunFailed){$prev=@($earlier|?{$_.Parent.FullName -eq $qa})|Select-Object -First 1; if(!$prev){throw 'No earlier verification folder for this QA build to rerun.'}
 $sum=Get-Content (Join-Path $prev.FullName summary.txt); if(@($sum|?{$_ -match '^ERR lane job'}).Count){throw "$($prev.Name) has a lane job error with no suite name; run the full regression."}
 # Any suite with a failed check or any ERR line (including an attempt that later passed) is rerun.
 $Only=@($sum|%{if($_ -match '^(\S+): \d+ pass / [1-9]\d* fail'){$matches[1]}elseif($_ -match '^ERR (\S+) '){$matches[1]}}|Select-Object -Unique)
 if(!$Only.Count){throw "$($prev.Name) has no failed suites to rerun."}}
[void][IO.Directory]::CreateDirectory($verification); $log=Join-Path $verification summary.txt
# Summary writes retry briefly so a reader holding the file cannot drop a suite's line.
function Add-Summary([string]$line){for($i=0;$i -lt 20;$i++){try{[IO.File]::AppendAllText($log,$line+[Environment]::NewLine);return}catch{Start-Sleep -Milliseconds 250}};throw "Could not record: $line"}
if($Only){Add-Summary ("PARTIAL run of {0}{1}; a release still needs one full regression" -f ($Only -join ', '),$(if($RerunFailed){" (failed in $($prev.Name))"}else{''}))}
# Tag as written in the summary (InPrivate runs get -private); -Only filters on it.
function Get-Tag($name,$extra){$name+$(if($extra.InPrivate){'-private'}else{''})}
function Test-Wanted([string]$tag){!$Only -or $tag -in $Only}
$runs=@(@('Startup',@{}),@('EarlyNavigation',@{}),@('ShieldNavigation',@{}),@('Pdf',@{}),@('Pdf',@{InPrivate=$true}),@('StaySignedIn',@{}),@('Passwords',@{}),@('MenuStyle',@{}),@('SpaceSubmenu',@{}),@('NativeMenus',@{}),@('Identity',@{}),@('SpaceWorkspaces',@{}),@('BookmarkFolders',@{}),@('DarkRepair',@{}),@('PopupIdle',@{}),@('AppearancePopup',@{}),@('PrivacyPage',@{}),@('PermissionManager',@{}),@('StartupPrivacy',@{}),@('AppUpdate',@{}),@('EngineUpdate',@{}),@('NewTab',@{}),@('FilterWorker',@{}),@('Maintenance',@{NoWindowUi=$true}),@('Store',@{}),@('Extensions',@{}),@('InstallReview',@{}),@('ExtensionUpdates',@{}),@('TwitchUpdates',@{}),@('Welcome',@{}),@('LinksAndDarkSites',@{}),@('BundledExtension',@{}),@('WebsiteDark',@{}),@('DarkFlash',@{}),@('Preferences',@{}),@('SettingsRows',@{}),@('SavePrompt',@{}),@('InternalPages',@{}),@('InternalPages',@{InPrivate=$true}),@('Tabs',@{}),@('MotionClicks',@{}),@('ManyTabs',@{}),@('Discard',@{}),@('DiscardSweep',@{}),@('ChromeLayout',@{}),@('Session',@{}),@('Downloads',@{}),@('DownloadResume',@{}),@('DownloadCloseWarning',@{}),@('DownloadCloseWarning',@{InPrivate=$true}),@('UpdateRestartDownload',@{}),@('Spaces',@{}),@('PageTools',@{}),@('PrintPanel',@{}),@('PagePrompts',@{}),@('Capture',@{}),@('Library',@{}),@('ManagementPages',@{}),@('Palette',@{}),@('Accessibility',@{}),@('PrivacyData',@{}),@('BlockAttribution',@{}),@('StorageBoundary',@{}),@('ThirdPartyCookies',@{}),@('ErrorBox',@{}),@('RendererCrash',@{}),@('CrashLog',@{}),@('BrowserCrash',@{}),@('RestoreCrash',@{}),@('ControllerRetry',@{}),@('Workflows',@{}),@('SessionRecovery',@{}),@('SmallScreen',@{}),@('WindowPlace',@{}),@('SecureDns',@{}),@('DownloadButton',@{}),@('Reader',@{}),@('ReaderMedia',@{}),@('TranslationFiles',@{}),@('Import',@{}),@('Permissions',@{}),@('Security',@{}),@('HttpsSuccess',@{}),@('Navigation',@{}),@('Controls',@{}),@('Documents',@{NoWindowUi=$true}),@('Profiles',@{NoWindowUi=$true}),@('WindowModes',@{}),@('StoragePartition',@{}),@('Stress',@{}),@('Everyday',@{}),@('WindowMove',@{}),@('BugSweep',@{}))
# Suites that inject faults run against the fault-injection build (-FaultExe, same source with --features fault-injection); the others against the normal build.
# Since 0.10.37 the test hooks that skip a review or confirmation, start a real import, force an update check or redirect an endpoint (RAIJIN_TEST_*) exist only in the fault-injection build, so every suite that uses one runs there.
$faultSuites=@('ControllerRetry','UpdateRestartDownload','PrivacyData','AppUpdate','ManagementPages','StoragePartition','Extensions','ExtensionUpdates','TwitchUpdates','Store','Import','Maintenance','FilterWorker','TranslationFiles','Welcome','LinksAndDarkSites','Discard','DiscardSweep','DiscardPressureRule','DiscardIdleRule','SpaceWorkspaces','Documents','BugSweep','MotionClicks','CrashLog') # Documents runs -NoWindowUi, which uses the test-only --test-open-file/--test-eager-home hooks the normal build refuses
# The two real-threshold discard timing suites (the 30-minute idle rule and the 5-minute memory-pressure rule) take about 40 minutes and run by default; -SkipLongRules leaves them out (recorded in the summary).
if(-not $SkipLongRules){$runs+=,@('DiscardPressureRule',@{});$runs+=,@('DiscardIdleRule',@{})}else{Add-Summary 'SKIPPED DiscardPressureRule and DiscardIdleRule (-SkipLongRules)'}
# One suite with its retry rule; returns its summary lines. Runs inline (serial phase) or inside a lane job (parallel phase).
$runOne={param($name,$extra,$suiteExe,$verification,$td)
 $lines=[Collections.Generic.List[string]]::new()
 $tag=$name+$(if($extra.InPrivate){'-private'}else{''})
 $out=Join-Path $verification $tag; New-Item -ItemType Directory $out | Out-Null
 # Foreground-dependent suites refuse to type unless the exact owned window is foreground (the owner may be using the PC). That
 # refusal is an environment condition, not a product result: retry up to twice in a fresh results folder, record every
 # attempt, and keep the failure if it never passes. Assertions are not changed.
 for($attempt=1;$attempt -le 3;$attempt++){
  $try=if($attempt -eq 1){$out}else{"$out-attempt$attempt"}; if($attempt -gt 1){New-Item -ItemType Directory $try | Out-Null}
  $blocked=$false;$message=$null
  try{ & "$td\Test-NativeShell$name.ps1" -NativeExe $suiteExe -Output "$try\result.json" @extra *> "$try\log.txt" }catch{ $message=$_.Exception.Message;$blocked=($message -match 'foreground') }
  if($blocked -and $attempt -lt 3){$lines.Add("BLOCKED $tag attempt $attempt (foreground refused, nothing typed); retrying");Start-Sleep -Seconds 20;continue}
  if($message){$lines.Add("ERR $tag attempt $attempt $message")}
  if($attempt -gt 1){Copy-Item "$try\result.json" "$out\result.json" -Force -ErrorAction SilentlyContinue;Copy-Item "$try\log.txt" "$out\log.txt" -Force -ErrorAction SilentlyContinue;$lines.Add("NOTE $tag final result is attempt $attempt")}
  break }
 if(!(Test-Path "$out\result.json")){$lines.Add("ERR $tag missing result; inspect suite log");return $lines}
 $j=Get-Content "$out\result.json" -Raw | ConvertFrom-Json
 $lines.Add(("{0}: {1} pass / {2} fail; failure={3}" -f $tag, @($j.checks|?{$_.success}).Count, @($j.checks|?{!$_.success}).Count, $j.failure))
 $lines}
# Release time (owner, 2026-12-07: "optimize it so it doesn't take an hour"): suites that only drive their own owned window with
# window messages run in -Lanes parallel lanes (default 6, measured 2026-12-08); every suite that needs the foreground window, keyboard, mouse cursor,
# screen or clipboard, and the timing/measurement-sensitive ones, run afterwards one at a time exactly as before. Each suite still
# uses its own disposable data folder and loopback server; assertions and the retry rule are unchanged. -Lanes 1 = fully serial.
$serialSuites=@('DarkRepair','DarkFlash','EarlyNavigation','ShieldNavigation','MenuStyle','Pdf','Navigation','Profiles','AppearancePopup','NewTab','InstallReview','SavePrompt','PageTools','PrintPanel','PagePrompts','Capture','Accessibility','Workflows','Permissions','WindowModes','Everyday','PopupIdle','Stress','Discard','DiscardSweep','DiscardPressureRule','DiscardIdleRule','ManagementPages','ReaderMedia','BlockAttribution','WindowMove','StorageBoundary','Passwords','Downloads','Reader','BugSweep','Welcome','ManyTabs') # Welcome looks for a welcome window on the whole desktop, and Controls opens one too. Others:  # these failed only in a lane: ReaderMedia, BlockAttribution (0.10.187); StorageBoundary, Passwords, Downloads, Reader (0.10.196-0.10.198, passed alone every time)
$postSuites=@('TestBoundary','FaultIsolation','Translate')
if($Only){$known=@($runs|%{Get-Tag $_[0] $_[1]})+$postSuites; $unknown=@($Only|?{$_ -notin $known}); if($unknown){throw "Unknown suite tag(s): $($unknown -join ', ') (long rules need no -SkipLongRules)"}}
# Lists of suite arrays are List[object] throughout: PowerShell would unroll a lone suite array into its fields.
$plan=[Collections.Generic.List[object]]::new(); foreach($r in $runs){$name=$r[0];$extra=$r[1].Clone();$suiteExe=$exe
 if(!(Test-Wanted (Get-Tag $name $extra))){continue}
 if($name -in $faultSuites){ if(!$FaultExe){Add-Summary "SKIPPED $name (needs -FaultExe: it uses fault-injection commands the normal build does not contain)";continue}; $suiteExe=$FaultExe }
 if($name -eq 'SessionRecovery' -and $FaultExe){$extra['FaultExe']=$FaultExe}
 if($name -eq 'Pdf' -and $FaultExe -and !$extra['InPrivate']){$extra['FaultExe']=$FaultExe} # local --open-file check needs the owned test build
 if($name -eq 'Workflows' -and $FaultExe){$extra['HelperExe']=$FaultExe}
 if($name -eq 'DownloadCloseWarning' -and $FaultExe){$extra['SecondExe']=$FaultExe} # the second launch carries owned-profile flags the normal build refuses
 $plan.Add(@($name,$extra,$suiteExe,($Lanes -gt 1 -and $name -notin $serialSuites)))}
# The three cross-build suites (they take both builds); return their summary lines like $runOne.
$runPost={param($name,$exe,$FaultExe,$verification,$td,$qa)
 $lines=[Collections.Generic.List[string]]::new(); $out=Join-Path $verification $name; New-Item -ItemType Directory $out | Out-Null
 if(!$FaultExe){$lines.Add("SKIPPED $name (needs -FaultExe: it uses fault-injection commands the normal build does not contain)");return $lines}
 try{ if($name -eq 'Translate'){& "$td\Test-NativeShellTranslate.ps1" -NativeExe $FaultExe -Output "$out\result.json" -GlueScript "$qa\Assets\Translation\raijin-translate.js" *> "$out\log.txt"}
  else{& "$td\Test-NativeShell$name.ps1" -NormalExe $exe -FaultExe $FaultExe -Output "$out\result.json" *> "$out\log.txt"} }catch{ $lines.Add("ERR $name $($_.Exception.Message)") }
 if(!(Test-Path "$out\result.json")){$lines.Add("ERR $name missing result");return $lines}
 $j=Get-Content "$out\result.json" -Raw | ConvertFrom-Json
 $lines.Add(("{0}: {1} pass / {2} fail{3}" -f $name, @($j.checks|?{$_.success}).Count, @($j.checks|?{!$_.success}).Count, $(if($name -eq 'Translate'){''}else{"; failure=$($j.failure)"})))
 $lines}
# Lane suites start longest-first (times from the newest earlier full run, measured as suite folder creation to result write) so no long
# suite starts last and leaves the other lanes idle; suites with no earlier time sort in the middle. Order never changes assertions.
$durations=@{}; $ref=$earlier|?{@(Get-ChildItem $_.FullName -Directory).Count -ge 40}|Select-Object -First 1
if($ref){foreach($d in Get-ChildItem $ref.FullName -Directory){$r=Join-Path $d.FullName result.json; if(Test-Path $r){$durations[$d.Name]=((Get-Item $r).LastWriteTime-$d.CreationTime).TotalSeconds}}}
$laneItems=[Collections.Generic.List[object]]::new(); $serialItems=[Collections.Generic.List[object]]::new(); foreach($x in $plan){if($x[3]){$laneItems.Add($x)}else{$serialItems.Add($x)}}
$laneKey={param($x)$t=Get-Tag $x[0] $x[1];if($durations.ContainsKey($t)){[double]$durations[$t]}else{60.0}}
$laneItems.Sort([Comparison[object]]{param($a,$b)(& $laneKey $b).CompareTo((& $laneKey $a))})
$postItems=@($postSuites|?{Test-Wanted $_})
$started=Get-Date
if($ref){Add-Summary "ORDER lanes longest-first from $($ref.Parent.Name)\$($ref.Name)"}
# Lane phase, then the one-at-a-time suites, then the three cross-build suites. Running the one-at-a-time list beside the lanes was
# trialed on 0.10.187 (2026-12-08) and rejected: Pdf, AppearancePopup and PrivacyData failed that pass in this order.
# A test web engine whose Raijin is gone (a suite that ended before its engine shut down) keeps running and slows later suites:
# 68 such engines made Documents fail on two builds on 2026-12-08. Only engines of owned test profiles (RaijinDevTests) whose root
# process no longer has its Raijin parent are stopped, with their own children; a live lane's engines always have their parent.
# -MinAgeSeconds leaves engines that were orphaned a moment ago to finish shutting down by themselves.
function Stop-OrphanTestEngines([int]$MinAgeSeconds=120){
 $all=@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' OR Name='RaijinNative.exe'"); $byId=@{}; foreach($x in $all){$byId[[int]$x.ProcessId]=$x}
 $cutoff=(Get-Date).AddSeconds(-$MinAgeSeconds); $n=0
 foreach($w in @($all|?{$_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like '*\RaijinDevTests\*' -and $_.CommandLine -notmatch '--type='})){
  $parent=$byId[[int]$w.ParentProcessId]
  if(($parent -and $parent.Name -eq 'RaijinNative.exe' -and $parent.CreationDate -le $w.CreationDate) -or $w.CreationDate -gt $cutoff){continue}
  foreach($c in @($all|?{[int]$_.ParentProcessId -eq [int]$w.ProcessId -and $_.Name -eq 'msedgewebview2.exe'})+@($w)){try{Stop-Process -Id $c.ProcessId -Force -ErrorAction Stop;$n++}catch{}}}
 # Helpers left behind by an engine that is already gone (crash reporters outlive their browser): any owned test engine process whose parent no longer exists.
 $live=@{}; foreach($x in Get-Process){$live[$x.Id]=$true}
 foreach($w in @($all|?{$_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like '*\RaijinDevTests\*' -and $_.CommandLine -match '--type=' -and !$live[[int]$_.ParentProcessId] -and $_.CreationDate -le $cutoff})){try{Stop-Process -Id $w.ProcessId -Force -ErrorAction Stop;$n++}catch{}}
 if($n){Add-Summary "CLEANUP stopped $n orphaned test engine process(es)"}}
Stop-OrphanTestEngines 0
# Old test profiles go before the first suite and this run's own profiles after the last one, never while suites are being timed.
function Clear-Profiles([hashtable]$options){try{$r=& "$td\Clear-TestProfiles.ps1" @options;if($r.deleted -or $r.left){Add-Summary "CLEANUP deleted $($r.deleted) test profile folder(s), $($r.inUse) in use, $($r.left) left"}}catch{Add-Summary "NOTE test profile cleanup: $($_.Exception.Message)"}}
Clear-Profiles @{}
$sweepSetting=$env:RAIJIN_TEST_SWEEP;$env:RAIJIN_TEST_SWEEP='off' # inherited by the lane jobs
try{
$queue=[Collections.Generic.Queue[object]]::new();foreach($x in $laneItems){$queue.Enqueue($x)}
$jobs=@()
while($queue.Count -or $jobs.Count){
 while($queue.Count -and $jobs.Count -lt $Lanes){$x=$queue.Dequeue();$jobs+=Start-Job -ScriptBlock $runOne -ArgumentList $x[0],$x[1],$x[2],$verification,$td}
 $done=Wait-Job -Job $jobs -Any -Timeout 5
 if($done){Stop-OrphanTestEngines}
 foreach($jb in @($jobs|?{$_.State -in 'Completed','Failed','Stopped'})){foreach($l in @(Receive-Job $jb -ErrorAction SilentlyContinue)){if($l -is [string]){Add-Summary $l}};if($jb.State -ne 'Completed'){Add-Summary "ERR lane job $($jb.State): $($jb.ChildJobs[0].JobStateInfo.Reason)"};Remove-Job $jb;$jobs=@($jobs|?{$_.Id -ne $jb.Id})}}
foreach($x in $serialItems){Stop-OrphanTestEngines 15;foreach($l in (& $runOne $x[0] $x[1] $x[2] $verification $td)){Add-Summary $l}}
foreach($n in $postItems){foreach($l in (& $runPost $n $exe $FaultExe $verification $td $qa)){Add-Summary $l}}
}finally{$env:RAIJIN_TEST_SWEEP=$sweepSetting}
Stop-OrphanTestEngines 0
Add-Summary ("TIME all suites {0:n1} min with {1} lane(s)" -f ((Get-Date)-$started).TotalMinutes,$Lanes)
# After a failure the profiles stay for the investigation; a later run removes them once they are six hours old.
if(@(Get-Content $log|Where-Object {$_ -match '^ERR |\b[1-9][0-9]* fail\b'}).Count){Add-Summary 'NOTE test profiles of this run kept because of the failure'}else{Start-Sleep -Seconds 65;Clear-Profiles @{IdleMinutes=1;CreatedAfter=$started}} # the wait lets the last suite's profiles pass the one-minute rule, which protects tests of another session
Add-Summary 'DONE'; Get-Content $log

if(@(Get-Content $log|Where-Object {$_ -match '^ERR |\b[1-9][0-9]* fail\b'}).Count){throw 'Regression failures retained; inspect summary and exact reports.'}
