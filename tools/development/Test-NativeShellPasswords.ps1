[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Password saving and autofill end to end (WebView2's own password manager), OWNED loopback sign-in page, disposable profiles and
# made-up test credentials only. Text goes in through the page's DevTools input (Input.insertText to the focused field of this owned
# page; no Windows keystrokes) and the save offer is accepted through UI Automation on this window's own engine UI. Autofill is read
# only as the page's :-webkit-autofill state (the engine keeps the password value from page script until a person interacts); the
# password store is never read. Cases: a sign-in offers to save; after "Save" the next visit fills both fields; it still fills after
# a full restart; a private window offers nothing and fills nothing.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
if(Test-Path -LiteralPath $Output){throw 'Use fresh evidence output.'}
$user='raijin-test-user';$pass='Dummy-not-a-real-password-7'
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port
$server=[powershell]::Create().AddScript({param($l) while($true){try{$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000}catch{return};try{$s=$c.GetStream();$r=[IO.StreamReader]::new($s);$line=$r.ReadLine();$len=0;while(($h=$r.ReadLine()) -ne $null -and $h.Length -gt 0){if($h -like 'Content-Length:*'){$len=[int]$h.Substring(15).Trim()}}
 if($len -gt 0){$buf=New-Object char[] $len;$got=0;while($got -lt $len){$k=$r.Read($buf,$got,$len-$got);if($k -le 0){break};$got+=$k}}
 $path=($line -split ' ')[1]
 if($line.StartsWith('POST')){$head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 303 See Other`r`nLocation: /home`r`nContent-Length: 0`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length)}
 else{$body=if($path -eq '/home'){'<title>HOME</title><p>Signed in</p>'}else{'<title>LOGIN</title><form method=post action=/session><input id=u name=username autocomplete=username><input id=p type=password name=password autocomplete=current-password><button id=b type=submit>Sign in</button></form>'}
  $b=[Text.Encoding]::UTF8.GetBytes($body);$head=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nCache-Control: no-store`r`nConnection: close`r`n`r`n");$s.Write($head,0,$head.Length);$s.Write($b,0,$b.Length)}}finally{$c.Close()}}}).AddArgument($l);$null=$server.BeginInvoke()
$base="http://127.0.0.1:$port"
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$roots=[Collections.Generic.List[string]]::new();$script:p=$null;$script:data=$null;$script:dbg=0
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$r=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-passwords-'+[guid]::NewGuid().ToString('N'));$roots.Add($r);$d=Join-Path $r data;[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data,[string[]]$extra){$script:data=$data;$script:dbg=9400+(Get-Random -Maximum 400);$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=$($script:dbg)"
 try{$script:p=Start-Process $NativeExe -ArgumentList (@('--data-dir',('"'+$data+'"'),'--test-open-file')+@($extra|Where-Object{$_})) -PassThru}finally{Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue}
 if((Wait-Window $script:p 30) -eq [IntPtr]::Zero){throw 'No window'};for($i=0;$i -lt 60;$i++){Start-Sleep -Milliseconds 250;try{Send-NativeCommand $script:p $data 'state';break}catch{}};Start-Sleep 2}
function Stop-Owned{Stop-NativeFixture $script:p $script:data;$dir=Split-Path $script:data;for($i=0;$i -lt 60 -and @(Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($dir)}).Count;$i++){Start-Sleep -Milliseconds 250}}
function Page($path){Send-NativeCommand $script:p $script:data "navigate-active:$base$path";$t=$null;for($i=0;$i -lt 40 -and !$t;$i++){Start-Sleep -Milliseconds 250;try{$t=@((Invoke-RestMethod "http://127.0.0.1:$($script:dbg)/json" -TimeoutSec 3)|Where-Object{$_.type -eq 'page' -and $_.url -eq "$base$path"})[0]}catch{}}
 if(!$t){throw "page $path not found"};$ws=New-Object Net.WebSockets.ClientWebSocket;[void]$ws.ConnectAsync([Uri]$t.webSocketDebuggerUrl,[Threading.CancellationToken]::None).GetAwaiter().GetResult();$ws}
function Eval($ws,$js){$id=0;(Cdp $ws ([ref]$id) 'Runtime.evaluate' @{expression=$js;returnByValue=$true;userGesture=$true}).result.result.value}
function Type-Into($ws,$field,$text){[void](Eval $ws "document.getElementById('$field').focus()");$id=10;[void](Cdp $ws ([ref]$id) 'Input.insertText' @{text=$text})}
# The engine's save offer is its own popup window ("Save your password?") in this window's process tree. It is found by owning
# process and title (UI Automation's top-level list does not include it), then its Save button through UI Automation.
if(-not('PwWin' -as [type])){Add-Type -Namespace '' -Name PwWin -MemberDefinition '[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f,IntPtr l);public delegate bool EnumProc(IntPtr h,IntPtr l);[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h,System.Text.StringBuilder s,int n);[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);'}
function Offer-Window{$ids=@(Tree $script:p.Id);$found=[IntPtr]::Zero
 [PwWin]::EnumWindows({param($h,$x) $wp=0;[void][PwWin]::GetWindowThreadProcessId($h,[ref]$wp);if($ids -contains [int]$wp -and [PwWin]::IsWindowVisible($h)){$t=New-Object Text.StringBuilder 256;[void][PwWin]::GetWindowText($h,$t,256);if($t.ToString() -match '^Save (your )?password'){$script:offer=$h;return $false}};$true},[IntPtr]::Zero)|Out-Null;$script:offer}
function Find-Save($sec){$deadline=[DateTime]::UtcNow.AddSeconds($sec);while([DateTime]::UtcNow -lt $deadline){$script:offer=[IntPtr]::Zero;$h=Offer-Window
  if($h -ne [IntPtr]::Zero){$w=[Windows.Automation.AutomationElement]::FromHandle($h)
   $btn=$w.FindFirst([Windows.Automation.TreeScope]::Descendants,(New-Object Windows.Automation.AndCondition((New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button)),(New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty,'Save')))))
   if($btn){return $btn}}
  Start-Sleep -Milliseconds 500};$null}
function Sign-In{$ws=Page '/login';Type-Into $ws 'u' $user;Type-Into $ws 'p' $pass;[void](Eval $ws "document.getElementById('b').click()");try{$ws.Dispose()}catch{}}
function Filled{$ws=Page '/login';Start-Sleep 2;$v=Eval $ws "JSON.stringify({u:document.getElementById('u').matches(':-webkit-autofill'),p:document.getElementById('p').matches(':-webkit-autofill')})";try{$ws.Dispose()}catch{};$v|ConvertFrom-Json}
try{
 $d=New-Data;Start-Owned $d
 Sign-In;$save=Find-Save 15
 Check 'signing in offers to save the password' ($save -ne $null) $(if($save){'Save offer shown'}else{'no offer'})
 ($save.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)).Invoke();Start-Sleep 2
 $f=Filled
 Check 'after saving, the next visit to the sign-in page fills the user name and password' ($f.u -and $f.p) "username=$($f.u) password=$($f.p)"
 Stop-Owned;Start-Owned $d;$f=Filled;Stop-Owned
 Check 'after a full restart the saved sign-in is still filled' ($f.u -and $f.p) "username=$($f.u) password=$($f.p)"
 $d2=New-Data;Start-Owned $d2 @('--inprivate');Sign-In;$save=Find-Save 8;$f=Filled;Stop-Owned
 Check 'a private window neither offers to save nor fills' ($save -eq $null -and !$f.u -and !$f.p) "offer=$([bool]$save) username=$($f.u) password=$($f.p)"
}catch{$failure=$_.Exception.Message}finally{
 try{if($script:p -and !$script:p.HasExited){Stop-NativeFixture $script:p $script:data}}catch{}
 foreach($r in $roots){Get-CimInstance Win32_Process|Where-Object{$_.CommandLine -and $_.CommandLine.Contains($r)}|ForEach-Object{Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}}
 $l.Stop();$server.Dispose()
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned loopback sign-in page, made-up credentials, disposable profiles; DevTools text input to the owned page and UI Automation on the owned engine UI only; the password store is never read.'}|ConvertTo-Json -Depth 5|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
if($failure){throw $failure}
