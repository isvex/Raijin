# Shared QA helpers for the benchmark scripts (dot-source this file). Never touches a personal profile.
# Before a suite starts, remove profiles that finished tests left behind (at most every 30 minutes and for one minute; a full
# regression run does it itself and turns this off for its suites). A cleanup problem never stops a test.
if($env:RAIJIN_TEST_SWEEP -ne 'off'){try{[void](& (Join-Path $PSScriptRoot 'Clear-TestProfiles.ps1') -IfDue -MaxSeconds 60)}catch{Write-Warning "Test profile cleanup: $($_.Exception.Message)"}}
Add-Type -AssemblyName System.Net.Http,System.Windows.Forms,Microsoft.VisualBasic,UIAutomationClient,UIAutomationTypes,System.Drawing
Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern bool MoveWindow(System.IntPtr h,int x,int y,int w,int ht,bool r); [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h,int c);'
function Tree($rootPid){$all=Get-CimInstance Win32_Process|Select-Object ProcessId,ParentProcessId;$ids=New-Object System.Collections.Generic.List[int];$ids.Add($rootPid);for($i=0;$i -lt $ids.Count;$i++){foreach($c in $all|Where-Object {$_.ParentProcessId -eq $ids[$i]}){if(-not $ids.Contains([int]$c.ProcessId)){$ids.Add([int]$c.ProcessId)}}};$ids}
# One owned fixture command for native (--test-open-file). Retries while Windows still holds the previous command file as
# delete-pending (the cause of rare "Access is denied" writes), then waits until native has taken it.
function Send-NativeCommand($process,$dataDirectory,[string]$text){
 $ownedRoot=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA RaijinDevTests))+[IO.Path]::DirectorySeparatorChar
 $target=[IO.Path]::GetFullPath($dataDirectory);if(!$target.StartsWith($ownedRoot,[StringComparison]::OrdinalIgnoreCase)){throw 'Refusing fixture command outside owned QA data.'}
 $f=Join-Path $target ('native-commands-'+$process.Id+'.txt')
 # Write a side file and rename it in one step: an in-place write could be read half-written on a loaded PC, run twice, or both.
 $tmp="$f.$([Guid]::NewGuid().ToString('N')).tmp"; [IO.File]::WriteAllText($tmp,$text)
 for($i=0;$i -lt 100;$i++){try{[IO.File]::Move($tmp,$f);break}catch [UnauthorizedAccessException],[IO.IOException]{Start-Sleep -Milliseconds 20}}
 if(Test-Path -LiteralPath $tmp){Remove-Item -LiteralPath $tmp -Force;throw "Could not hand over the command: $text"}
 for($i=0;$i -lt 150;$i++){try{if(!(Test-Path -LiteralPath $f)){return}}catch{};Start-Sleep -Milliseconds 20};throw "Native did not take the command: $text"
}
function Stop-NativeFixture($process,$dataDirectory){
 if(!$process -or $process.HasExited){return}
 $ownedRoot=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA RaijinDevTests))+[IO.Path]::DirectorySeparatorChar
 $target=[IO.Path]::GetFullPath($dataDirectory)
 if(!$target.StartsWith($ownedRoot,[StringComparison]::OrdinalIgnoreCase)){throw 'Refusing fixture command outside owned QA data.'}
 # Existing opt-in --test-open-file protocol, no Windows UI automation/input.
 [IO.File]::WriteAllText((Join-Path $target ('native-commands-'+$process.Id+'.txt')),'exit')
 if(!$process.WaitForExit(10000)){foreach($child in (Tree $process.Id)|Sort-Object -Descending){Stop-Process -Id $child -Force -ErrorAction SilentlyContinue}}
}
function Cdp($socket,[ref]$id,[string]$method,$params=@{}){
 $id.Value++;$mine=$id.Value;$limit=New-Object Threading.CancellationTokenSource(25000);$token=$limit.Token
 $bytes=[Text.Encoding]::UTF8.GetBytes((@{id=$mine;method=$method;params=$params}|ConvertTo-Json -Depth 8 -Compress))
 [void]$socket.SendAsync([ArraySegment[byte]]$bytes,[Net.WebSockets.WebSocketMessageType]::Text,$true,$token).GetAwaiter().GetResult()
 $buffer=New-Object byte[] 262144
 while($true){
  $stream=New-Object IO.MemoryStream
  do{$r=$socket.ReceiveAsync([ArraySegment[byte]]$buffer,$token).GetAwaiter().GetResult();$stream.Write($buffer,0,$r.Count)}until($r.EndOfMessage)
  $doc=[Text.Encoding]::UTF8.GetString($stream.ToArray())|ConvertFrom-Json
  if($doc.id -eq $mine){return $doc}
 }
}
function Place($h){[void][W.U]::ShowWindow($h,9);$a=[Windows.Forms.Screen]::PrimaryScreen.WorkingArea;[void][W.U]::MoveWindow($h,$a.Left+40,$a.Top+40,1400,900,$true);Start-Sleep -Milliseconds 600}
function ById($root,$id){$root.FindFirst([Windows.Automation.TreeScope]::Descendants,(New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::AutomationIdProperty,$id)))}
function Screenshot($path){$b=[Windows.Forms.SystemInformation]::VirtualScreen;$bmp=New-Object Drawing.Bitmap($b.Width,$b.Height);$g=[Drawing.Graphics]::FromImage($bmp);$g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size);$bmp.Save($path);$g.Dispose();$bmp.Dispose()}
function Wait-Window($p,$seconds=40){$clock=[Diagnostics.Stopwatch]::StartNew();$h=[IntPtr]::Zero;while($clock.Elapsed.TotalSeconds -lt $seconds -and $h -eq [IntPtr]::Zero){$p.Refresh();$h=$p.MainWindowHandle;Start-Sleep -Milliseconds 100};$h}
# Raijin: place the window, wait until startup has finished, and complete a fresh profile's first-run introduction.
# The welcome opens only after startup (MainWindow.OnLoaded: first tab selected, then MaybeShowWelcome), which on a fresh
# profile can be seconds after the window appears; clicking through only what existed after a fixed 3 s left it open, so
# the next launch on that profile met "already running" and measured nothing.
function Test-RaijinTabSelected($root){
 $buttons=$root.FindAll([Windows.Automation.TreeScope]::Descendants,(New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button)))
 foreach($b in $buttons){try{if($b.Current.Name.EndsWith(' (selected)')){return $true}}catch{}}
 $false
}
# From 0.9.1 a fresh profile shows the welcome as its own top-level window first (the browser waits off-screen); older
# builds show it as a dialog inside the browser window. Look in every top-level window of the process.
function Find-RaijinWelcome($p){
 foreach($w in [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,(New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty,$p.Id)))){
  if(ById $w 'WelcomeStep'){return $w}
 }
 $null
}
function Get-RaijinBrowserWindow($p){
 foreach($w in [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,(New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty,$p.Id)))){
  if(ById $w 'AddressBox'){return [IntPtr]$w.Current.NativeWindowHandle}
 }
 [IntPtr]::Zero
}
function Prepare-Raijin($p,[int]$StartupSeconds=45){
 $h=Wait-Window $p;if($h -eq [IntPtr]::Zero){throw 'Raijin window did not appear.'}
 Start-Sleep -Seconds 1
 $clock=[Diagnostics.Stopwatch]::StartNew();$readyAt=$null
 while($clock.Elapsed.TotalSeconds -lt $StartupSeconds){
  $browser=Get-RaijinBrowserWindow $p;if($browser -ne [IntPtr]::Zero){$h=$browser}
  if(Find-RaijinWelcome $p){break}
  $root=[Windows.Automation.AutomationElement]::FromHandle($h)
  if($null -eq $readyAt -and (Test-RaijinTabSelected $root)){$readyAt=$clock.Elapsed.TotalSeconds}
  if($null -ne $readyAt -and $clock.Elapsed.TotalSeconds-$readyAt -ge 4){break}
  Start-Sleep -Milliseconds 250
 }
 for($i=0;$i -lt 16;$i++){
  $welcome=Find-RaijinWelcome $p;if(-not $welcome){break}
  $b=(ById $welcome 'WelcomeFinish');if(-not $b -or $b.Current.IsOffscreen){$b=ById $welcome 'WelcomeNext'};if(-not $b){break}
  $b.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke();Start-Sleep -Milliseconds 700
 }
 if(Find-RaijinWelcome $p){throw 'Raijin welcome did not close.'}
 $browser=Get-RaijinBrowserWindow $p;if($browser -ne [IntPtr]::Zero){$h=$browser}
 # Wait for startup to finish (a tab selected) when the welcome was shown before the engine was ready.
 $root=[Windows.Automation.AutomationElement]::FromHandle($h)
 while($clock.Elapsed.TotalSeconds -lt $StartupSeconds -and -not (Test-RaijinTabSelected $root)){Start-Sleep -Milliseconds 250}
 Place $h
 $h
}
# Keystrokes are only ever sent after the target window is verified as the foreground window.
Add-Type -Namespace W -Name F -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr h); [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h,out uint pid); [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a,uint b,bool attach); [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();'
function Use-Foreground($p,$h){
 $ok=([W.U]::GetForegroundWindow() -eq $h)
 for($i=0;$i -lt 10 -and -not $ok;$i++){
  [Microsoft.VisualBasic.Interaction]::AppActivate($p.Id);Start-Sleep -Milliseconds 300;$ok=([W.U]::GetForegroundWindow() -eq $h)
  if(-not $ok){ # Windows refuses focus changes from background processes; sharing the foreground thread's input state is the documented way around it.
   $pidOut=[uint32]0;$fgThread=[W.F]::GetWindowThreadProcessId([W.U]::GetForegroundWindow(),[ref]$pidOut);$me=[W.F]::GetCurrentThreadId()
   [void][W.F]::AttachThreadInput($me,$fgThread,$true);[void][W.F]::SetForegroundWindow($h);[void][W.F]::AttachThreadInput($me,$fgThread,$false)
   Start-Sleep -Milliseconds 300;$ok=([W.U]::GetForegroundWindow() -eq $h)
  }
 }
 if(-not $ok){throw 'Raijin could not be brought to the foreground; nothing was typed.'}
}
# Submit a URL in Raijin's address bar (optionally in a new tab).
function Open-InRaijin($p,$url,[switch]$NewTab){
 $h=Prepare-Raijin $p
 Submit-RaijinUrl $p $h $url -NewTab:$NewTab
}
function Submit-RaijinUrl($p,$h,$url,[switch]$NewTab){
 $root=[Windows.Automation.AutomationElement]::FromHandle($h)
 if($NewTab){Use-Foreground $p $h;[System.Windows.Forms.SendKeys]::SendWait('^t');Start-Sleep -Milliseconds 700}
 $bar=ById $root 'AddressBox';if(-not $bar){throw 'Raijin address bar not found.'}
 $bar.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($url)
 Use-Foreground $p $h;$bar.SetFocus();Start-Sleep -Milliseconds 300
 if([W.U]::GetForegroundWindow() -ne $h){throw 'Foreground changed before submit; nothing was typed.'}
 [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
}
# Memory and CPU of a browser's whole process tree: private working set (what Task Manager calls Memory), by role.
function Get-TreeStats($rootPid){
 $ids=Tree $rootPid
 $perf=@{};Get-CimInstance Win32_PerfFormattedData_PerfProc_Process|Where-Object {$ids -contains [int]$_.IDProcess}|ForEach-Object{$perf[[int]$_.IDProcess]=$_}
 $cmd=@{};Get-CimInstance Win32_Process|Where-Object {$ids -contains [int]$_.ProcessId}|ForEach-Object{$cmd[[int]$_.ProcessId]=$_}
 $roles=@{};$cpuRole=@{};$cpu=0.0;$total=0.0;$count=0
 foreach($id in $ids){
  if(-not $perf.ContainsKey($id)){continue}
  $line=[string]$cmd[$id].CommandLine;$name=[string]$cmd[$id].Name
  $role=if($line -match '--maintenance'){'maintenance'}elseif($line -match '--type=(renderer|gpu-process|crashpad-handler|utility)'){$Matches[1]}elseif($line -match '--type=([\w-]+)'){'other'}elseif($name -match '^(Raijin|Raijin)'){'host'}else{'browser'}
  $mb=[double]$perf[$id].WorkingSetPrivate/1MB;$total+=$mb;$count++
  if($roles.ContainsKey($role)){$roles[$role]+=$mb}else{$roles[$role]=$mb}
  try{$s=(Get-Process -Id $id -ErrorAction Stop).TotalProcessorTime.TotalSeconds;$cpu+=$s;if($cpuRole.ContainsKey($role)){$cpuRole[$role]+=$s}else{$cpuRole[$role]=$s}}catch{}
 }
 $by=[ordered]@{};$cb=[ordered]@{};foreach($k in ($roles.Keys|Sort-Object)){$by[$k]=[math]::Round($roles[$k],1);$cb[$k]=[math]::Round($cpuRole[$k],1)}
 [pscustomobject]@{privateMB=[math]::Round($total,1);processes=$count;cpuSeconds=[math]::Round($cpu,2);byRole=$by;cpuByRole=$cb}
}
