[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Native bundled Twitch extension updates (0.9.58+), as WPF StageBundledTtvUpdate/TwitchUpdatePreview: the extension has no
# key, so it is replaced in place and keeps its engine identity. (1) A newer copy shipped with Raijin replaces an older
# installed one (an owned fixture rewrites the installed manifest to an older version). (2) A loopback stand-in for GitHub
# serves GosuDRM/TTV-AB release metadata and a redirected Chrome asset built from the bundled package: final releases are
# staged and applied at the next start; new access waits for review; prereleases, digest mismatches and foreign download
# addresses are refused. Owned data and loopback only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
if(Test-Path $Output){throw 'Use fresh output.'}
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-ttvupdates-'+[guid]::NewGuid().ToString('N'));$assets=Join-Path $work assets;[void][IO.Directory]::CreateDirectory($assets)
$bundled=Join-Path (Split-Path $NativeExe) 'Assets\TTV-AB.zip'
# A release package: the bundled archive with its manifest version (and optionally permissions) changed.
function Package($version,$extraPermission){
 $out=Join-Path $assets "ttv-ab-$version-chrome.zip";$src=[IO.Compression.ZipFile]::OpenRead($bundled);$mem=[IO.MemoryStream]::new();$dst=[IO.Compression.ZipArchive]::new($mem,[IO.Compression.ZipArchiveMode]::Create,$true)
 try{foreach($e in $src.Entries){if($e.FullName.EndsWith('/')){[void]$dst.CreateEntry($e.FullName);continue};$r=$e.Open();$ms=[IO.MemoryStream]::new();$r.CopyTo($ms);$r.Dispose();[byte[]]$b=$ms.ToArray()
  if($e.FullName -match '(^|/)manifest\.json$'){$t=[Text.Encoding]::UTF8.GetString($b);$t=[regex]::Replace($t,'"version"\s*:\s*"[0-9.]+"',"`"version`": `"$version`"");if($extraPermission){$t=[regex]::Replace($t,'"permissions"\s*:\s*\[',"`"permissions`": [`"$extraPermission`", ")};$b=[Text.Encoding]::UTF8.GetBytes($t)}
  $n=$dst.CreateEntry($e.FullName);$w=$n.Open();$w.Write($b,0,$b.Length);$w.Dispose()}}finally{$dst.Dispose();$src.Dispose()}
 [IO.File]::WriteAllBytes($out,$mem.ToArray());$h=(Get-FileHash $out -Algorithm SHA256).Hash.ToLower();@{version=$version;size=(Get-Item $out).Length;sha=$h}
}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
function Release($pkg,$behavior='ok'){
 $tag="v$($pkg.version)";$name="ttv-ab-$($pkg.version)-chrome.zip";$url=if($behavior -eq 'foreign'){"https://evil.test/GosuDRM/TTV-AB/releases/download/$tag/$name"}else{"$base/GosuDRM/TTV-AB/releases/download/$tag/$name"}
 $digest=if($behavior -eq 'digest'){'0'*64}else{$pkg.sha}
 @{id=42;url="$base/api/repos/GosuDRM/TTV-AB/releases/42";tag_name=$tag;draft=$false;prerelease=($behavior -eq 'prerelease');assets=@(@{name=$name;size=$pkg.size;digest="sha256:$digest";browser_download_url=$url})}|ConvertTo-Json -Depth 5|Set-Content (Join-Path $work release.json)
}
$server=Start-Job -ArgumentList $port,$work -ScriptBlock {
 param($port,$work)
 $l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();[IO.File]::WriteAllText((Join-Path $work ready),'1')
 try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 10;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{
  $s=$c.GetStream();$r=[IO.StreamReader]::new($s);$request=$r.ReadLine();if(!$request){continue};$headers=@();while($h=$r.ReadLine()){$headers+=$h}
  $target=($request -split ' ')[1];[IO.File]::AppendAllText((Join-Path $work requests.txt),"$target`t$(($headers|?{$_ -match '^(Cookie|Authorization):'}) -join '|')`n");$status='200 OK';$extra=''
  if($target -eq '/api/repos/GosuDRM/TTV-AB/releases/latest'){$body=[IO.File]::ReadAllBytes((Join-Path $work release.json))}
  elseif($target -match '^/GosuDRM/TTV-AB/releases/download/v[^/]+/(ttv-ab-[0-9.]+-chrome\.zip)$'){$status='302 Found';$extra="Location: http://127.0.0.1:$port/objects/$($Matches[1])?token=x`r`n";$body=[byte[]]@()}
  elseif($target -match '^/objects/(ttv-ab-[0-9.]+-chrome\.zip)\?token=x$'){$body=[IO.File]::ReadAllBytes((Join-Path $work "assets/$($Matches[1])"))}
  else{$status='404 Not Found';$body=[byte[]]@()}
  $header=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Length: $($body.Length)`r`nContent-Type: application/octet-stream`r`n${extra}Connection: close`r`n`r`n");$s.Write($header,0,$header.Length);$s.Write($body,0,$body.Length)
 }catch{}finally{$c.Dispose()}}}finally{$l.Stop()}
}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new();$old=$env:RAIJIN_TEST_GITHUB_BASE
$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data);$ext=Join-Path $data Extensions
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($p,$v){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command not taken: $v"};Start-Sleep -Milliseconds 300}
function Launch{$env:RAIJIN_TEST_GITHUB_BASE=$base;$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;$env:RAIJIN_TEST_GITHUB_BASE=$old;$running.Add($p)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $p 'ext-list';break}catch{}};$p}
function Close($p){Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000);[void]$running.Remove($p);Start-Sleep 2}
function Ext($p){Cmd $p 'state';Get-Content (Join-Path $data native-extensions-state.txt) -Raw}
function Upd($p){Cmd $p 'state';Get-Content (Join-Path $data native-extupdates-state.txt) -Raw}
function Wait($p,$what,$pattern){for($i=0;$i -lt 80;$i++){$s=if($what -eq 'ext'){Ext $p}else{Upd $p};if($s -match $pattern){return $s};Start-Sleep -Milliseconds 250};throw "State timeout: $pattern ($s)"}
function Ttv{Get-ChildItem $ext -Directory -Filter 'builtin-ttv-*'}
function Live{$m=Get-Content (Join-Path (Ttv)[0].FullName manifest.json) -Raw;[regex]::Match($m,'"version"\s*:\s*"([0-9.]+)"').Groups[1].Value}
function Index($p){$rows=@((Ext $p) -split "`n"|?{$_ -like 'ext=*'});for($i=0;$i -lt $rows.Count;$i++){if($rows[$i] -match ';bundled=true;'){return $i}};throw 'Bundled row not found.'}
try{
 for($i=0;$i -lt 60 -and !(Test-Path (Join-Path $work ready));$i++){Start-Sleep -Milliseconds 100}
 $p=Launch;$e=Wait $p 'ext' 'ext=([a-p]{32});enabled=true;bundled=true;';$id=[regex]::Match($e,'ext=([a-p]{32});enabled=true;bundled=true;').Groups[1].Value;$shipped=Live;Close $p
 # (1) An older installed copy (owned fixture) is replaced by the copy shipped with this build.
 $mf=Join-Path (Ttv)[0].FullName manifest.json;$t=[IO.File]::ReadAllText($mf);[IO.File]::WriteAllText($mf,[regex]::Replace($t,'"version"\s*:\s*"[0-9.]+"','"version": "25.9.0"'))
 $p=Launch;$e=Wait $p 'ext' "ext=$id;enabled=true;bundled=true;";$u=Wait $p 'upd' "record=$id;failed=;"
 Check 'a newer shipped Twitch copy replaces an older installed one in place and keeps its identity' ((Live) -eq $shipped -and $u -notmatch 'pending=' -and @(Ttv).Count -eq 1 -and !(Test-Path (Join-Path $ext "reload-required-$id")) -and @(Get-ChildItem $ext -Directory -Filter 'rollback-*').Count -eq 0) "live=$(Live) shipped=$shipped"
 # (2) Publisher releases.
 $next=[version]$shipped;$v1="$($next.Major).$($next.Minor).$($next.Build+1)";$v2="$($next.Major).$($next.Minor).$($next.Build+2)"
 $p1=Package $v1;$p2=Package $v2 'bookmarks'
 Remove-Item (Join-Path $work requests.txt) -ErrorAction SilentlyContinue
 Release $p1;Cmd $p 'ext-update-check';$u=Wait $p 'upd' "pending=$id;version=$([regex]::Escape($v1));review=false;approved=false"
 $req=@(Get-Content (Join-Path $work requests.txt))
 Check 'a final release is fetched from the publisher repository through its redirect, without cookies, and staged' ($req.Count -eq 3 -and $req[0] -eq "/api/repos/GosuDRM/TTV-AB/releases/latest`t" -and $req[1] -like "/GosuDRM/TTV-AB/releases/download/v$v1/*" -and $req[2] -like '/objects/*' -and (Live) -eq $shipped) ($req -join ' | ')
 Close $p;$p=Launch;$e=Wait $p 'ext' "ext=$id;enabled=true;bundled=true;";$u=Wait $p 'upd' "record=$id;failed=;"
 Check 'the release applies at the next start under the same identity' ((Live) -eq $v1 -and $u -notmatch 'pending=' -and @(Get-ChildItem $ext -Filter 'update-*.zip').Count -eq 0) "live=$(Live)"
 foreach($case in @('prerelease','digest','foreign')){Release $p2 $case;Cmd $p 'ext-update-check';Start-Sleep 2;$u=Upd $p;$e=Ext $p
  Check "a $case release is refused and nothing is staged" ($u -notmatch 'pending=' -and @(Get-ChildItem $ext -Filter 'update-*.zip').Count -eq 0 -and $e -match 'status=Some checks failed') (($e -split "`n")[0])}
 Release $p2;Cmd $p 'ext-update-check';[void](Wait $p 'upd' "pending=$id;version=$([regex]::Escape($v2));review=true;approved=false")
 Close $p;$p=Launch;[void](Wait $p 'ext' "ext=$id;enabled=true;bundled=true;")
 Check 'a release asking for new access waits for review' ((Live) -eq $v1 -and (Upd $p) -match "pending=$id;version=$([regex]::Escape($v2));review=true;approved=false") "live=$(Live)"
 Cmd $p ('ext-update-review:'+(Index $p));[void](Wait $p 'upd' "approved=true");Close $p;$p=Launch;[void](Wait $p 'ext' "ext=$id;enabled=true;bundled=true;");$u=Wait $p 'upd' "record=$id;failed=;"
 Check 'after review it applies at the next start' ((Live) -eq $v2 -and $u -notmatch 'pending=' -and $u -match "record=$id;.*update=Automatic publisher updates \(GosuDRM/TTV-AB\)") "live=$(Live) $($u -replace "`n",' ')"
 Close $p
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($p in @($running)){Stop-NativeFixture $p $data;[void]$p.WaitForExit(15000)};$env:RAIJIN_TEST_GITHUB_BASE=$old;Stop-Job $server;Remove-Job $server
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned data; a loopback stand-in for the GitHub API and release download (with a redirect); release packages rebuilt from the bundled archive with only version/permissions changed. Real WebView2 registration. The older installed copy is an owned fixture edit. No live GitHub/TLS, six-hour timer or foreground review dialog.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
