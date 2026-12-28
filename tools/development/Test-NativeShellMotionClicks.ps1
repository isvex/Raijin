[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Clicks while tabs are moving: a click, a close or a drag always reaches the tab that is drawn under the pointer, in both tab layouts.
# The owned fault build holds its animation clock (motion-clock), so each click lands at an exact point of the movement. No real input is sent.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$o=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"})}
function Start-Owned($vertical){
 $data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/motion-clicks-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
 [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=4`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=$vertical`n")
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 for($i=0;$i -lt 150 -and !(Test-Path (Join-Path $data security-checks.txt));$i++){Start-Sleep -Milliseconds 200};@{p=$p;data=$data}}
function Cmd($o,$v){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 200 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 50};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 150}
function Places($o){Cmd $o 'tab-places';@(Get-Content (Join-Path $o.data native-tab-places.txt)|%{$m=@{};foreach($pair in $_ -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]@{id=$m.tab;at=[int[]]($m.at -split ',');drawn=$(if($m.drawn){[int[]]($m.drawn -split ',')})}})}
function Active($o){Cmd $o 'state';foreach($l in Get-Content (Join-Path $o.data native-state.txt)){if($l -match '^tab=' -and $l -match 'active=true' -and $l -match '(^|;)id=(\d+)'){return $matches[2]}}}
function Ids($t){($t|%{$_.id}) -join ','}
function Inside($r,$x,$y){$r -and $x -ge $r[0] -and $x -lt $r[2] -and $y -ge $r[1] -and $y -lt $r[3]}
# As a real pointer: it moves there (a narrow tab shows its close button only under the pointer), then presses.
function Click($o,$x,$y){Cmd $o "hover-at:${x}:$y`nhover-at:${x}:$y`nclick-at:${x}:$y"}
# Fresh strip of six tabs at rest, the first one selected.
function Rest($o){Cmd $o 'motion-clock:run';$n=@(Places $o).Count;if($n -gt 6){Cmd $o ((@("close:1")*($n-6)) -join "`n")}elseif($n -lt 6){Cmd $o ((@('new-tab')*(6-$n)) -join "`n")};Start-Sleep -Milliseconds 500;Cmd $o 'select-tab:0';Start-Sleep -Milliseconds 300;Places $o}
try{
 foreach($vertical in 'false','true'){
  $name=if($vertical -eq 'true'){'sidebar'}else{'top tabs'};$o=Start-Owned $vertical;Cmd $o 'motion:on'
  $closeX={param($r) $r[2]-$(if($vertical -eq 'true'){23}else{16})};$mid={param($r) [int](($r[1]+$r[3])/2)}
  if($vertical -eq 'true'){Cmd $o 'slim-sidebar:false'}
  $change=if($vertical -eq 'true'){'move-tab:5,1'}else{'page-new-tab:about:blank'}
  $t=Rest $o;Check "$name`: six tabs at rest are drawn where they are laid out" ($t.Count -eq 6 -and !($t|?{($_.at -join ',') -ne ($_.drawn -join ',')})) (($t|%{"$($_.at -join ',')/$($_.drawn -join ',')"}) -join ' ')
  # Another tab comes in front (one opens at the top, one moves up in the sidebar) just before the close button of a tab is pressed.
  foreach($ms in 0,20,60,200){
   $t=Rest $o;$want=$t[3];Cmd $o "motion-clock:0`n$change"
   Cmd $o "motion-clock:$ms";$now=Places $o;$w=$now|?{$_.id -eq $want.id};$x=& $closeX $w.drawn;$y=& $mid $w.drawn
   $laid=($now|?{Inside $_.at $x $y}|Select-Object -First 1).id
   Click $o $x $y;$after=Places $o
   Check "$name`: $ms ms after the tabs change, the close button seen closes its own tab" ($after.Count -eq $now.Count-1 -and !($after|?{$_.id -eq $want.id})) "wanted=$($want.id) laid out there=$laid before=$(Ids $now) after=$(Ids $after)"
   # The same moment, a click on the tab itself.
   $t=Rest $o;$want=$t[4];Cmd $o "motion-clock:0`n$change";Cmd $o "motion-clock:$ms";$w=Places $o|?{$_.id -eq $want.id};$x=$w.drawn[0]+30;$y=& $mid $w.drawn
   Click $o $x $y;$got=Active $o;Check "$name`: $ms ms after the tabs change, a click selects the tab seen there" ($got -eq $want.id) "wanted=$($want.id) selected=$got"
  }
  # Closing tabs quickly in one place still closes one after the other, however early the next click comes.
  foreach($ms in 0,40,100){
   $t=Rest $o;Cmd $o 'motion-clock:0';$x=& $closeX $t[1].at;$y=& $mid $t[1].at;Cmd $o "hover-at:${x}:$y`nhover-at:${x}:$y"
   foreach($i in 1..3){Cmd $o "click-at:${x}:$y";Cmd $o "motion-clock:$ms"}
   $after=Places $o;Check "$name`: three quick closes $ms ms apart close the three tabs that come under the pointer" ((Ids $after) -eq "$($t[0].id),$($t[4].id),$($t[5].id)") "before=$(Ids $t) after=$(Ids $after)"
  }
  Cmd $o 'motion-clock:run';Start-Sleep -Milliseconds 400;$t=Places $o;Check "$name`: everything settles where it is laid out" (!($t|?{($_.at -join ',') -ne ($_.drawn -join ',')})) ''
  Cmd $o 'motion-state';$m=Get-Content (Join-Path $o.data native-motion-state.txt);Start-Sleep 1;Cmd $o 'motion-state';$n=Get-Content (Join-Path $o.data native-motion-state.txt);Check "$name`: no animation frames once nothing moves" ($m -eq $n) "$m / $n"
  Stop-NativeFixture $o.p $o.data;$o=$null
 }
}catch{$failure="$($_.Exception.Message) line $($_.InvocationInfo.ScriptLineNumber)"}finally{if($o -and !$o.p.HasExited){Stop-Process -Id $o.p.Id -Force -ErrorAction SilentlyContinue}}
[ordered]@{checks=$checks;failure=$failure;passed=@($checks|?{$_.success}).Count;total=$checks.Count;exe=$NativeExe;sha256=(Get-FileHash $NativeExe).Hash}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output -Encoding UTF8
$checks|%{'{0,-5} {1}{2}' -f $(if($_.success){'PASS'}else{'FAIL'}),$_.name,$(if(!$_.success){" :: $($_.value)"})};if($failure){"FAILURE: $failure";exit 1};if($checks|?{!$_.success}){exit 1}
