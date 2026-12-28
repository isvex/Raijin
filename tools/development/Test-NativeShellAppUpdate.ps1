[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native Raijin updates (0.9.68+, ADR 0053), end to end on an owned copy of the QA package folder: a loopback stand-in for
# GitHub lists releases and serves redirected, signed raijin-update.json manifests and packages made with
# New-NativeUpdatePackage.ps1, signed by a disposable in-memory P-256 key that only the test-mode override trusts (the
# production Ed25519 key is covered by the unit test against the real published 0.9.20 envelope). Checks: "latest" when only
# the WPF line or a prerelease is published; refusals (bad signature, foreign repository, expired, rate limit, package
# digest mismatch, replay); a package whose program fails its self-check is rolled back on close; a good package downloads
# automatically and installs on "Restart to update", and Raijin reopens updated; the switch persists; requests carry no
# cookies or credentials. Owned windows/data only, loopback only, nothing outside RaijinDevTests is changed.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
. (Join-Path $PSScriptRoot NativeTestCrypto.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
if(-not ('NativeUpdWin' -as [type])){Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class NativeUpdWin {
 delegate bool Enum(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Enum f, IntPtr l);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, StringBuilder l);
 public static IntPtr Control(IntPtr root, int id){ IntPtr found=IntPtr.Zero; EnumChildWindows(root,(h,l)=>{ if(GetDlgCtrlID(h)==id){found=h;return false;} return true; },IntPtr.Zero); return found; }
 public static string Text(IntPtr h){ var sb=new StringBuilder(1024); SendText(h,0x000D,(IntPtr)1024,sb); return sb.ToString(); } }
'@}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-appupdate-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$srv=Join-Path $work srv;$appDir=Join-Path $work app;$data=Join-Path $work data;foreach($d in $srv,$data){[void][IO.Directory]::CreateDirectory($d)}
# The program folder under test is an owned copy; the QA package itself is never changed.
$source=Split-Path ([IO.Path]::GetFullPath($NativeExe));robocopy $source $appDir /E /XD verification verification-regressions /NFL /NDL /NJH /NJS /NP | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../../Raijin/native/raijin-shell/THIRD-PARTY-NOTICES.md') -Destination (Join-Path $appDir THIRD-PARTY-NOTICES.md)
$exe=Join-Path $appDir RaijinNative.exe;$exeHash=(Get-FileHash $exe).Hash
$key=[RaijinTestCrypto]::NewKey('p256');$spki=[Convert]::ToBase64String([RaijinTestCrypto]::Spki($key))
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
# Packages: good (the same program plus a marker file) and broken (its program fails the self-check).
$good=Join-Path $work pkg-good;robocopy $appDir $good /E /NFL /NDL /NJH /NJS /NP | Out-Null;[IO.File]::WriteAllText((Join-Path $good Assets/update-marker.txt),'0.11.1.0')
$broken=Join-Path $work pkg-broken;robocopy $appDir $broken /E /NFL /NDL /NJH /NJS /NP | Out-Null;Copy-Item "$env:SystemRoot\System32\where.exe" (Join-Path $broken RaijinNative.exe) -Force
$built=@{}
foreach($b in @(@('0.11.1.0',11,$good),@('0.11.0.0',10,$broken),@('0.11.1.1',9,$good),@('0.11.1.2',12,$good))){$built[$b[0]]=& (Join-Path $PSScriptRoot New-NativeUpdatePackage.ps1) -SourceDirectory $b[2] -Version $b[0] -Sequence $b[1] -OutputDirectory (Join-Path $work "out-$($b[0])")}
function Sign([string]$payload){[byte[]]$bytes=[Text.Encoding]::UTF8.GetBytes($payload);[byte[]]$sig=([Security.Cryptography.ECDsa]$key).SignData($bytes,[Security.Cryptography.HashAlgorithmName]::SHA256);@{payload=[Convert]::ToBase64String($bytes);signature=[Convert]::ToBase64String($sig)}}
# Publishes one release list: the WPF line, optionally a native release with a variant of its signed manifest.
function Publish([string]$version,[string]$behavior='ok'){
 Get-ChildItem $srv -File|Remove-Item
 $list=@(@{tag_name='v0.9.20.0';draft=$false;prerelease=$false;published_at='2026-11-01T00:00:00Z';assets=@(@{name='legacy-update.json';browser_download_url="$base/isvex/Raijin/releases/download/v0.9.20.0/legacy-update.json"})})
 if($version){$b=$built[$version];$tag=$b.tag;$name=Split-Path $b.package -Leaf
  $payload=[IO.File]::ReadAllText($b.payload)
  if($behavior -eq 'repo'){$payload=$payload.Replace('"isvex/Raijin"','"someone/else"')}
  if($behavior -eq 'expired'){$payload=$payload -replace '"issuedUtc": "[^"]+"','"issuedUtc": "2025-01-01T00:00:00+00:00"' -replace '"expiresUtc": "[^"]+"','"expiresUtc": "2025-06-01T00:00:00+00:00"'}
  if($behavior -eq 'digest'){$payload=$payload -replace '"sha256": "[0-9a-f]+"',('"sha256": "'+('0'*64)+'"')}
  $envelope=Sign $payload;if($behavior -eq 'tamper'){$s=[Convert]::FromBase64String($envelope.signature);$s[5]=$s[5] -bxor 1;$envelope.signature=[Convert]::ToBase64String($s)}
  ($envelope|ConvertTo-Json -Compress)|Set-Content (Join-Path $srv raijin-update.json) -NoNewline;Copy-Item $b.package (Join-Path $srv $name)
  # Release titles carry the public label (display only); the broken package has none, to test the neutral wording.
  $release=@{tag_name=$tag;draft=$false;prerelease=($behavior -eq 'prerelease');published_at='2026-11-02T00:00:00Z';assets=@(@{name='raijin-update.json';browser_download_url="$base/isvex/Raijin/releases/download/$tag/raijin-update.json"},@{name=$name;browser_download_url="$base/isvex/Raijin/releases/download/$tag/$name"})}
  if($version -like '0.11.1.*'){$release.name='Raijin 0.11.1'};$list+=$release}
 (ConvertTo-Json @($list) -Depth 5 -Compress)|Set-Content (Join-Path $srv releases.json) -NoNewline
 if($behavior -eq 'ratelimit'){[IO.File]::WriteAllText((Join-Path $srv ratelimit.flag),'1')}
}
$server=Start-Job -ArgumentList $port,$work,$srv -ScriptBlock {
 param($port,$work,$srv)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$s.ReadTimeout=2000;$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};$headers=@();while($h=$r.ReadLine()){$headers+=$h}
  $target=($request -split ' ')[1];[IO.File]::AppendAllText((Join-Path $work requests.txt),"$target`t$(($headers|?{$_ -match '^(Cookie|Authorization):'}) -join '|')`n");$status='200 OK';$extra='';$file=$null
  if(Test-Path (Join-Path $srv ratelimit.flag)){$status='403 Forbidden'}
  elseif($target -eq '/api/repos/isvex/Raijin/releases?per_page=30'){$file=Join-Path $srv releases.json}
  elseif($target -match '^/isvex/Raijin/releases/download/[A-Za-z0-9.-]+/([A-Za-z0-9.-]+)$'){$status='302 Found';$extra="Location: http://127.0.0.1:$port/objects/$($Matches[1])?token=x`r`n"}
  elseif($target -match '^/objects/([A-Za-z0-9.-]+)\?token=x$' -and (Test-Path (Join-Path $srv $Matches[1]))){$file=Join-Path $srv $Matches[1]}
  else{$status='404 Not Found'}
  $body=if($file){[IO.File]::ReadAllBytes($file)}else{,[byte[]]@()};$contentType='application/octet-stream'
  if($target -match '^/tabs/(first|second)$'){$status='200 OK';$contentType='text/html';$body=[Text.Encoding]::UTF8.GetBytes("<!doctype html><title>Restore $($Matches[1])</title><link rel=icon href='data:,'><h1>Owned restart fixture</h1>")}
  $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Length: $($body.Length)`r`nContent-Type: $contentType`r`n${extra}Connection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{if($_.Exception.Message -notmatch "timed out|Unable to read"){[IO.File]::AppendAllText((Join-Path $work server-errors.txt),"$([DateTime]::UtcNow.ToString('o')) $($_.Exception.Message)`n")}}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null;$old=@($env:RAIJIN_TEST_GITHUB_BASE,$env:RAIJIN_TEST_UPDATE_KEY)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function State{Cmd 'state';$t=Get-Content (Join-Path $data native-update-state.txt) -Raw;$m=@{};foreach($pair in ($t -split "`n")[0].Trim() -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};$m.text=(($t -split "`n")[1] -replace '^text=','').Trim();[pscustomobject]$m}
function Run{Cmd 'update-check';for($i=0;$i -lt 240;$i++){$s=State;if($s.state -notin 'checking','downloading'){return $s};Start-Sleep -Milliseconds 250};State}
function Ours{@(Get-Process RaijinNative -ErrorAction Ignore|?{$_.Path -and $_.Path.StartsWith($appDir+'\',[StringComparison]::OrdinalIgnoreCase)})}
function Launch{$env:RAIJIN_TEST_GITHUB_BASE=$base;$env:RAIJIN_TEST_UPDATE_KEY=$spki;try{$script:p=Start-Process $exe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru}finally{$env:RAIJIN_TEST_GITHUB_BASE=$old[0];$env:RAIJIN_TEST_UPDATE_KEY=$old[1]};for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state';return}catch{}};throw 'The owned window did not start.'}
# The updater runs the new program once with --update-self-check, from the same folder: a process that has ended is not the reopened window.
function Adopt($previous){for($i=0;$i -lt 240;$i++){$n=Ours|?{$_.Id -ne $previous}|Select-Object -First 1;if($n){$script:p=$n;for($j=0;$j -lt 80 -and !$n.HasExited;$j++){Start-Sleep -Milliseconds 250;try{Cmd 'state';return $true}catch{}}};Start-Sleep -Milliseconds 250};$false}
function Installed{for($i=0;$i -lt 360 -and !(Test-Path (Join-Path $data Updates\last-result.txt));$i++){Start-Sleep -Milliseconds 250};Start-Sleep -Milliseconds 200;Get-Content (Join-Path $data Updates\last-result.txt) -Raw -ErrorAction SilentlyContinue}
function Updaters{@(Get-Process raijin-updater -ErrorAction Ignore|?{$_.Path -and $_.Path.StartsWith($data+'\',[StringComparison]::OrdinalIgnoreCase)})}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=5`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteDark=false`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`n")
 $updates=New-Item -ItemType Directory (Join-Path $data Updates)
 $part=Join-Path $updates.FullName 'other-window.123.part';[IO.File]::WriteAllText($part,'Download in progress')
 $lease=[IO.File]::Open((Join-Path $updates.FullName 'download.lock'),'OpenOrCreate','Write','None')
 try{Launch;Check 'starting another window preserves a download whose lease is held' ((Test-Path -LiteralPath $part) -and [IO.File]::ReadAllText($part) -eq 'Download in progress') 'exclusive staging lease'}finally{$lease.Dispose()}
 Publish $null;$s=Run;Check 'with only the WPF line published, Raijin says it is on the latest version' ($s.state -eq 'latest' -and $s.text -eq "You're up to date.") "$($s.state): $($s.text)"
 Publish '0.11.1.0' 'prerelease';$s=Run;Check 'a native prerelease is not offered' ($s.state -eq 'latest') $s.text
 foreach($case in 'tamper','repo','expired','ratelimit'){
  if($case -eq 'repo'){Cmd settings;Cmd privacy-page}
  Publish '0.11.1.0' $case;$s=Run
  $want=@{tamper='*not signed by Raijin*';repo='*another product*';expired='*expired*';ratelimit='*GitHub is limiting*'}[$case]
  Check "a $case update is refused with a clear reason" ($s.state -eq 'failed' -and $s.text -like "Couldn't update: $want") $s.text
  if($case -eq 'repo'){
   Cmd state;$privacy=Get-Content (Join-Path $data native-settings-state.txt) -Raw
   Check 'an update result preserves the active privacy page' ($privacy.Contains('page=privacy') -and $privacy.Contains('visible=true')) $privacy
   Cmd settings;$p.Refresh();$status=[NativeUpdWin]::Text([NativeUpdWin]::Control($p.MainWindowHandle,214))
   Check 'returning to Settings refreshes its parked About status' ($status -eq $s.text) $status
   Cmd close-settings;Cmd close-settings
  }
 }
 Publish '0.11.0.0' 'digest';$s=Run;Check 'a package that does not match its signed digest is discarded' ($s.state -eq 'failed' -and $s.text -like '*did not match its signature*' -and !(Test-Path (Join-Path $data Updates\ready.json)) -and @(Get-ChildItem (Join-Path $data Updates) -Filter *.zip*).Count -eq 0) $s.text
 # A package whose program fails its self-check: downloaded automatically, then installed on close and rolled back.
 Publish '0.11.0.0';$s=Run;Check 'a newer update downloads automatically and waits for a restart' ($s.state -eq 'ready' -and $s.latest -eq '0.11.0.0' -and $s.text -like 'A new version of Raijin is ready*' -and (Test-Path (Join-Path $data Updates\Raijin-0.11.0.0-win-x64.zip))) $s.text
 $p.Refresh();[void][NativeUpdWin]::SendMessageW($p.MainWindowHandle,0x0016,[IntPtr]1,[IntPtr]::Zero)
 [void]$p.WaitForExit(30000)
 Check 'Windows end-session leaves the ready update staged without starting its installer' ($p.HasExited -and (Updaters).Count -eq 0 -and (Test-Path (Join-Path $data Updates\ready.json))) 'owned WM_ENDSESSION'
 $oldSwap=New-Item -ItemType Directory (Join-Path $appDir '.raijin-update-old')
 $newSwap=New-Item -ItemType Directory (Join-Path $appDir '.raijin-update-new')
 Move-Item -LiteralPath (Join-Path $appDir Assets) -Destination $oldSwap.FullName
 [void](New-Item -ItemType Directory (Join-Path $appDir Assets))
 [IO.File]::WriteAllText((Join-Path $appDir Assets/interrupted.txt),'Staged replacement')
 Copy-Item -LiteralPath $exe -Destination $newSwap.FullName
 [IO.File]::WriteAllText((Join-Path $appDir '.raijin-update-journal'),"publish-v1`n11`tRaijinNative.exe`n11`tAssets`n")
 Launch
 Check 'startup recovers an interrupted swap before loading the previous assets' ((Test-Path (Join-Path $appDir Assets/UnifiedRules.txt)) -and !(Test-Path (Join-Path $appDir Assets/interrupted.txt)) -and !(Test-Path (Join-Path $appDir '.raijin-update-journal'))) 'owned program folder and journal'
 [IO.File]::WriteAllText((Join-Path $data 'Updates/apply.lock'),'Stopped worker')
 Stop-NativeFixture $p $data;[void]$p.WaitForExit(30000);$r=Installed
 Check 'closing Raijin installs it, and a program that fails its self-check is rolled back' ($r -like 'failed=The new version did not start correctly, so Raijin was left unchanged.*' -and (Get-FileHash $exe).Hash -eq $exeHash -and !(Test-Path (Join-Path $appDir Assets/update-marker.txt)) -and @(Get-ChildItem $appDir -Force -Filter '.raijin-update*').Count -eq 0 -and !(Test-Path (Join-Path $data Updates\ready.json))) "result=$r"
 for($i=0;$i -lt 40 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 Launch;$s=State;Check 'the next start explains the failed update once' ($s.text -like "The last update couldn't be installed: The new version did not start correctly*") $s.text
 # The good package: downloaded automatically, installed by Restart to update; Raijin reopens updated.
 Publish '0.11.1.0';$s=Run;Check 'the next update is ready' ($s.state -eq 'ready' -and $s.latest -eq '0.11.1.0') $s.text
 # Load two owned pages with ordinary restoration disabled; update restart must restore them once.
 Cmd 'close-settings';Cmd "navigate-active:$base/tabs/first";[IO.File]::WriteAllText((Join-Path $data open.txt),"$base/tabs/second`n")
 for($i=0;$i -lt 50;$i++){Cmd state;$titles=(Get-Content (Join-Path $data native-tools-state.txt))[0];if($titles -like '*titles=Restore first|Restore second*'){break};Start-Sleep -Milliseconds 200}
 Check 'two owned tabs are loaded before the update restart' ($titles -like '*titles=Restore first|Restore second*') $titles
 Cmd 'settings';Start-Sleep 1;$h=$p.MainWindowHandle;$button=[NativeUpdWin]::Control($h,215);$label=[NativeUpdWin]::Text($button);$status=[NativeUpdWin]::Text([NativeUpdWin]::Control($h,214))
 Check 'Settings offers Restart to update and never a release page' ($label -eq 'Restart to update' -and $status -like 'Raijin 0.11.1 is ready*' -and [NativeUpdWin]::IsWindowEnabled($button)) "status=$status button=$label"
 $before=$p.Id;[void][NativeUpdWin]::SendMessageW($button,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero) # BM_CLICK on the owned button
 [void]$p.WaitForExit(30000);$back=Adopt $before;$r=if($back){(State).last}else{''} # The reopened window takes the one-time result
 Check 'Restart to update installs the update and reopens Raijin' ($r -eq 'installed=0.11.1.0' -and $back -and $p.Id -ne $before -and (Get-Content (Join-Path $appDir Assets/update-marker.txt) -Raw) -eq '0.11.1.0' -and (Test-Path (Join-Path $appDir .raijin-files)) -and @(Get-ChildItem $appDir -Force -Filter '.raijin-update*').Count -eq 0) "result=$r reopened=$back"
 foreach($tab in 0..1){Cmd "select:$tab";for($i=0;$i -lt 50;$i++){Cmd state;$tabs=@(Get-Content (Join-Path $data native-state.txt)|Where-Object {$_ -like 'tab=*'});if($tabs.Count -eq 2 -and $tabs[$tab] -match 'document=[1-9][0-9]*;'){break};Start-Sleep -Milliseconds 200}}
 $titles=(Get-Content (Join-Path $data native-tools-state.txt))[0];$prefs=Get-Content (Join-Path $data native-preferences-state.txt) -Raw
 Check 'Restart to update restores both tabs with ordinary restoration off' ($tabs.Count -eq 2 -and @($tabs|Where-Object {$_ -match 'document=[1-9][0-9]*;'}).Count -eq 2 -and $titles -like '*titles=Restore first|Restore second*' -and $prefs.Contains('restoreSession=false')) "tabs=$($tabs.Count); $titles; restore-off=$($prefs.Contains('restoreSession=false'))"
 $s=State
 Check 'the reopened Raijin reports the update and keeps nothing staged' ($s.text -eq 'Raijin was updated to 0.11.1.' -and !(Test-Path (Join-Path $data Updates\ready.json)) -and @(Get-ChildItem (Join-Path $data Updates) -Filter *.zip).Count -eq 0 -and (Get-Content (Join-Path $data app-update.v1) -Raw) -match 'sequence=11') $s.text
 Publish '0.11.1.1';$s=Run;Check 'an update with an older sequence is refused as a replay' ($s.state -eq 'failed' -and $s.text -like '*replay refused*') $s.text
 # Background update (scheduled task while Raijin is closed, ADR 0057): does nothing while Raijin is open; with Raijin closed it checks, downloads and installs silently.
 function Background{$env:RAIJIN_TEST_GITHUB_BASE=$base;$env:RAIJIN_TEST_UPDATE_KEY=$spki;try{$q=Start-Process $exe -ArgumentList @('--background-update','--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru;[void]$q.WaitForExit(120000);$q.ExitCode}finally{$env:RAIJIN_TEST_GITHUB_BASE=$old[0];$env:RAIJIN_TEST_UPDATE_KEY=$old[1]}}
 $state=Join-Path $data app-update.v1;[IO.File]::WriteAllText($state,((Get-Content $state -Raw) -replace 'checked=\d+','checked=0'))
 # (While Raijin is open the task exits at once; not asserted here because the tool shell's Store-app file virtualization hides the browser's real path from the folder check.)
 Stop-NativeFixture $p $data;[void]$p.WaitForExit(30000);Start-Sleep -Seconds 2;for($i=0;$i -lt 40 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 Remove-Item (Join-Path $data Updates\last-result.txt),(Join-Path $data Updates\ready.json) -ErrorAction SilentlyContinue;Publish '0.11.1.2'
 $code=Background;$r=Installed;for($i=0;$i -lt 40 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 Check 'with Raijin closed, the background update downloads and installs silently' ($code -eq 0 -and $r -eq 'installed=0.11.1.2' -and !(Test-Path (Join-Path $data Updates\ready.json)) -and @(Get-ChildItem (Join-Path $data Updates) -Filter *.zip).Count -eq 0 -and (Get-Content $state -Raw) -match 'sequence=12' -and @(Get-ChildItem $appDir -Force -Filter '.raijin-update*').Count -eq 0 -and (Ours).Count -eq 0) "exit=$code result=$r ready=$(Test-Path (Join-Path $data Updates\ready.json)) zips=$(@(Get-ChildItem (Join-Path $data Updates) -Filter *.zip).Count) state=$((Get-Content $state -Raw) -replace '\s+',';') left=$(@(Get-ChildItem $appDir -Force -Filter '.raijin-update*').Count) ours=$((Ours).Count)"
 Launch;$s=State;Check 'the next start reports the silent update once' ($s.text -eq 'Raijin was updated to 0.11.1.' -or $s.text -like 'Raijin was updated to*') $s.text
 [IO.File]::WriteAllText($state,((Get-Content $state -Raw) -replace 'checked=\d+','checked=0'));Stop-NativeFixture $p $data;[void]$p.WaitForExit(30000);Start-Sleep -Seconds 2
 Publish $null;$code=Background;Check 'the background update with nothing newer changes nothing and exits cleanly' ($code -eq 0 -and !(Test-Path (Join-Path $data Updates\ready.json))) "exit=$code"
 Launch
 Cmd 'settings';Start-Sleep 1;$h=$p.MainWindowHandle;$auto=[NativeUpdWin]::Control($h,216);[void][NativeUpdWin]::SendMessageW($auto,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 600;$s=State
 Check 'automatic updates can be turned off and the choice is saved' ($s.auto -eq 'false' -and (Get-Content (Join-Path $data app-update.v1) -Raw) -match 'auto=false') "auto=$($s.auto)"
 $req=@(Get-Content (Join-Path $work requests.txt))
 Check 'requests go only to release fixtures and the two owned tabs, without cookies or credentials' (@($req|?{$_ -notmatch '^(/api/repos/isvex/Raijin/releases\?per_page=30|/isvex/Raijin/releases/download/native-v[0-9.]+/[A-Za-z0-9.-]+|/objects/[A-Za-z0-9.-]+\?token=x|/tabs/(first|second))\t$'}).Count -eq 0 -and $req.Count -ge 20) "requests=$($req.Count)"
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($x in Ours){Stop-NativeFixture $x $data;[void]$x.WaitForExit(15000)}
 for($i=0;$i -lt 120 -and (Updaters).Count;$i++){Start-Sleep -Milliseconds 250}
 $env:RAIJIN_TEST_GITHUB_BASE=$old[0];$env:RAIJIN_TEST_UPDATE_KEY=$old[1];Stop-Job $server;Remove-Job $server;([IDisposable]$key).Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;serverErrors=@(Get-Content (Join-Path $work server-errors.txt) -ErrorAction Ignore);serverRequests=@(Get-Content (Join-Path $work requests.txt) -ErrorAction Ignore|Select-Object -Last 40);checks=$checks.ToArray();scope='Owned copy of the QA package folder and owned data; loopback GitHub stand-in with redirects; disposable P-256 test key trusted only via the test-mode override; packages built by New-NativeUpdatePackage.ps1. The production Ed25519 key is covered by the unit test against the real published 0.9.20 envelope. No native release is published; owner signing/publication of a real native package is not exercised.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
