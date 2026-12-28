[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output,[switch]$AddressSuggestions)
# An MSAA client reads the owned browser frame and popup controls and runs their default actions.
# UI Automation must see a tab and the zoom button through Windows' MSAA proxy. Owned windows/data only.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -AssemblyName Accessibility
# The legacy COM type library references the System.Runtime4 facade. Under modern PowerShell,
# suppress only CS1701 for this bridge; runtime MSAA/UIA assertions below still have to pass.
$accOptions=if($PSVersionTable.PSVersion.Major -ge 6){@{CompilerOptions='/nowarn:1701'}}else{@{}} # PowerShell 7 only; Windows PowerShell 5.1 has no -CompilerOptions
if(-not ('NativeAccWin2' -as [type])){Add-Type -ReferencedAssemblies Accessibility @accOptions @'
using System; using System.Runtime.InteropServices; using Accessibility;
public static class NativeAccWin2 {
 [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object o);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent,int id);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window,uint msg,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr window,uint msg,IntPtr w,string l);
 [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window,uint msg,IntPtr w,IntPtr l);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
 static IAccessible Client(IntPtr h){ var g=new Guid("618736E0-3C3D-11CF-810C-00AA00389B71"); object o; int hr=AccessibleObjectFromWindow(h,0xFFFFFFFC,ref g,out o); if(hr<0) throw new Exception("AccessibleObjectFromWindow "+hr); return (IAccessible)o; }
 public static object Hit(IntPtr h,int x,int y){ return Client(h).accHitTest(x,y); }
 public static void Act(IntPtr h,int i){ Client(h).accDoDefaultAction(i); }
 public static object Focus(IntPtr h){ return Client(h).accFocus; }
 public static void FocusChild(IntPtr h,int i){ Client(h).accSelect(1,i); }
 static IAccessible held;
 public static void Hold(IntPtr h){ held=Client(h); }
 public static bool RejectHeldAction(int i){
  try { held.accDoDefaultAction(i); return false; }
  catch(Exception e){
   if(e.HResult==unchecked((int)0x80070057) || e.HResult==unchecked((int)0x80010108)) return true;
   throw;
  }
  finally { held=null; }
 }
 public static string Dump(IntPtr h){ var a=Client(h); var sb=new System.Text.StringBuilder(); int n=a.accChildCount; for(int i=1;i<=n;i++){ int x,y,w,hh; a.accLocation(out x,out y,out w,out hh,i); sb.Append(i+"|"+a.get_accName(i)+"|"+a.get_accRole(i)+"|"+a.get_accState(i)+"|"+a.get_accDefaultAction(i)+"|"+x+","+y+","+w+","+hh+"|"+a.get_accDescription(i)+"\n"); } return sb.ToString(); } }
'@}
# The native UI Automation query runs in a fresh process: once a suite in this process has used the older .NET client (Passwords does),
# that client's own adapters replace Windows' for every later query here, native ones included, and the frame's tabs are no longer seen.
if(-not ('NativeTop' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;public static class NativeTop{[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int ht, uint flags);}'}
$uiaScript=Join-Path ([IO.Path]::GetTempPath()) ('raijin-uia-'+[guid]::NewGuid().ToString('N')+'.ps1')
[IO.File]::WriteAllText($uiaScript,@'
param([int]$x,[int]$y)
Add-Type @"
using System; using System.Runtime.InteropServices;
[ComImport, Guid("30cbe57d-d9d0-452a-ab13-7ac5ac4825ee"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IUia { [PreserveSig] int CompareElements(); [PreserveSig] int CompareRuntimeIds(); [PreserveSig] int GetRootElement(); [PreserveSig] int ElementFromHandle();
  [PreserveSig] int ElementFromPoint(NativeUia.POINT pt, out IUiaElement e); }
[ComImport, Guid("d22108aa-8ac5-49a5-837b-37bbb3d7591e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IUiaElement { [PreserveSig] int SetFocus(); [PreserveSig] int GetRuntimeId(); [PreserveSig] int FindFirst(); [PreserveSig] int FindAll(); [PreserveSig] int FindFirstBuildCache(); [PreserveSig] int FindAllBuildCache();
  [PreserveSig] int BuildUpdatedCache(); [PreserveSig] int GetCurrentPropertyValue(); [PreserveSig] int GetCurrentPropertyValueEx(); [PreserveSig] int GetCachedPropertyValue(); [PreserveSig] int GetCachedPropertyValueEx();
  [PreserveSig] int GetCurrentPatternAs(); [PreserveSig] int GetCachedPatternAs(); [PreserveSig] int GetCurrentPattern(); [PreserveSig] int GetCachedPattern(); [PreserveSig] int GetCachedParent(); [PreserveSig] int GetCachedChildren();
  [PreserveSig] int get_CurrentProcessId(out int id); [PreserveSig] int get_CurrentControlType(out int t); [PreserveSig] int get_CurrentLocalizedControlType([MarshalAs(UnmanagedType.BStr)] out string s); [PreserveSig] int get_CurrentName([MarshalAs(UnmanagedType.BStr)] out string s); }
public static class NativeUia {
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int ht, uint flags);
  public static string At(int x, int y){ var uia=(IUia)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("ff48dba4-60ef-4201-aa87-54103eef594e"))); IUiaElement e; int hr=uia.ElementFromPoint(new POINT{X=x,Y=y}, out e); if(hr<0||e==null) return "none:"+hr; int t; e.get_CurrentControlType(out t); string n; e.get_CurrentName(out n); return t+"|"+n; } }
"@
[NativeUia]::At($x,$y)
'@)
function Uia-At($x,$y){(& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $uiaScript $x $y|Out-String).Trim()}
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$running=[Collections.Generic.List[object]]::new()
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function New-Data{$d=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-acc-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($d);$d}
function Start-Owned($data){
 $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru
 $o=@{p=$p;data=$data};$running.Add($o)
 for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd $o 'state' 2;if(Test-Path (Join-Path $data native-preferences-state.txt)){break}}catch{}}
 Start-Sleep 1;$p.Refresh();$o.h=$p.MainWindowHandle;$o
}
function Cmd($o,$v,[int]$seconds=10){$f=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $seconds*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $f){Remove-Item $f -ErrorAction SilentlyContinue;throw "Command not taken: $v"};Start-Sleep -Milliseconds 400}
function Parse($line){$m=@{};foreach($pair in $line -split ';'){$k,$v=$pair -split '=',2;$m[$k]=$v};[pscustomobject]$m}
function Tabs($o){Cmd $o 'state';@(Get-Content (Join-Path $o.data native-state.txt)|?{$_ -match '^tab='}|%{Parse $_})}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Items($o){
 if(!$o.h){throw 'Accessible window is missing.'}
 @(([NativeAccWin2]::Dump($o.h)).Trim() -split "`n"|%{$f=$_ -split '\|',7;[pscustomobject]@{i=[int]$f[0];name=$f[1];role=[int]$f[2];state=[int]$f[3];action=$f[4];loc=$f[5];desc=$f[6]}})
}
function Panel($o,$title){
 $window=[IntPtr]::Zero
 while(($window=[NativeAccWin2]::FindWindowExW([IntPtr]::Zero,$window,'RaijinPopup',$title)) -ne 0){
  [uint32]$owner=0
  [void][NativeAccWin2]::GetWindowThreadProcessId($window,[ref]$owner)
  if($owner -eq $o.p.Id){return @{h=$window}}
 }
}
function Act($target,$item){[NativeAccWin2]::Act($target.h,$item.i);Start-Sleep -Milliseconds 400}
$listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$listener.Start();$port=$listener.LocalEndpoint.Port;$listener.Stop()
$server=Start-Job -ArgumentList $port -ScriptBlock {
 param($port)
 $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$listener.Start()
 $body='<title>Accessibility fixture</title><p>Local page</p>'
 $response=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n$body")
 try { while($true){
  if(!$listener.Pending()){Start-Sleep -Milliseconds 40;continue}
  $client=$listener.AcceptTcpClient();$client.ReceiveTimeout=1000
  try {
   $client.ReceiveTimeout=2000;$stream=$client.GetStream();$reader=[IO.StreamReader]::new($stream)
   while($reader.ReadLine()){}
   $stream.Write($response,0,$response.Length)
  } catch {} finally {$client.Dispose()}
 } } finally {$listener.Stop()}
}
try{
 $o=Start-Owned (New-Data)
 [IO.File]::WriteAllText((Join-Path $o.data open.txt),"about:blank`nabout:blank`nabout:blank`n");Start-Sleep 3
 Cmd $o 'pin:1';Cmd $o 'space-new:2:1:Work';Cmd $o 'select:0'
 $items=Items $o;$tabs=@($items|?{$_.role -eq 0x25});$spaces=@($items|?{$_.role -eq 0x40});$buttons=@($items|?{$_.role -in 0x2B,0x2C})
 Check 'the frame lists every tab, space header and toolbar button' ($tabs.Count -eq 4 -and $spaces.Count -eq 1 -and $spaces[0].name -eq 'Kumo Work, 1 tab' -and @($buttons.name) -contains 'Back' -and @($buttons.name) -contains 'Raijin menu' -and @($buttons.name) -contains 'New tab') (($items|%{"$($_.name)/$($_.role)"}) -join '; ')
 $sel=@($tabs|?{$_.state -band 2})
 Check 'exactly the active tab is selected; pinned and space tabs are described' ($sel.Count -eq 1 -and @($tabs|?{$_.desc -like '*Pinned*'}).Count -eq 1 -and @($tabs|?{$_.desc -like '*In Kumo Work*'}).Count -eq 1) "selected=$($sel.Count) descs=$(($tabs.desc) -join ',')"
 $back=$items|?{$_.name -eq 'Back'}
 Check 'Back is reported unavailable on a new tab' (($back.state -band 1) -ne 0) "state=$($back.state)"
 $r=New-Object NativeAccWin2+RECT;[void][NativeAccWin2]::GetWindowRect($o.h,[ref]$r)
 $inside=@($items|%{$x,$y,$w,$h=[int[]]($_.loc -split ',');$x -ge $r.L -and $y -ge $r.T -and $x+$w -le $r.R -and $y+$h -le $r.B -and $w -gt 0}) -notcontains $false
 $target=$tabs[2];$x,$y,$w,$h=[int[]]($target.loc -split ',');$hit=[NativeAccWin2]::Hit($o.h,$x+[int]($w/2),$y+[int]($h/2))
 Check 'every element has an on-screen location and hit testing finds tabs' ($inside -and $hit -eq $target.i) "inside=$inside hit=$hit expected=$($target.i)"
 # Default actions: select a tab, collapse a space, toggle website dark mode.
 [NativeAccWin2]::Act($o.h,$tabs[3].i);Start-Sleep -Milliseconds 600;$t=Tabs $o;$after=Items $o
 $nowSel=@($after|?{$_.role -eq 0x25 -and ($_.state -band 2)})
 Check 'the default action selects a tab and moves the selected state' ($nowSel.Count -eq 1 -and $nowSel[0].name -eq $tabs[3].name -and @($t|?{$_.active -eq 'true'}).Count -eq 1 -and ($t|?{$_.active -eq 'true'}).tab -ne '0') "selected=$($nowSel[0].i) active=$(($t|?{$_.active -eq 'true'}).tab)"
 $head=(Items $o|?{$_.role -eq 0x40})[0];[NativeAccWin2]::Act($o.h,$head.i);Start-Sleep -Milliseconds 600;$after=Items $o;$h2=($after|?{$_.role -eq 0x40})[0]
 Check 'the space header expands and collapses, and hidden tabs leave the list' (($h2.state -band 0x400) -ne 0 -and $h2.action -eq 'Expand' -and @($after|?{$_.role -eq 0x25}).Count -eq 3) "state=$($h2.state) tabs=$(@($after|?{$_.role -eq 0x25}).Count)"
 # UI Automation (Narrator's API) sees the tabs through the MSAA proxy.
 $tab=(Items $o|?{$_.role -eq 0x25})[0];$x,$y,$w,$h=[int[]]($tab.loc -split ',');[void][NativeTop]::SetWindowPos($o.h,[IntPtr](-1),0,0,0,0,0x13);Start-Sleep -Milliseconds 300;try{$seen=Uia-At ($x+[int]($w/2)) ($y+[int]($h/2))}finally{[void][NativeTop]::SetWindowPos($o.h,[IntPtr](-2),0,0,0,0,0x13)} # Owned window briefly topmost (no activation or input): other apps' windows may cover it
 Check 'native UI Automation (Narrator''s API) sees a tab as a named tab item' ($seen -eq "50019|$($tab.name)") "uia=$seen expected=50019|$($tab.name)"
 # Vertical layout: captions and toolbar precede the sidebar, whose navigation is last.
 Cmd $o 'menu-command:7';$v=Items $o
 $names=@($v.name)
 $heads=@($v|?{$_.role -eq 0x40})
 Check 'vertical layout lists captions and toolbar before the sidebar and its navigation' ($names[0] -eq 'Minimize' -and $heads.Count -eq 1 -and [array]::IndexOf($names,'Back') -gt 0 -and [array]::IndexOf($names,'Back') -lt ($heads[0].i-1) -and ($names[-3..-1] -join '|') -eq 'Saved|History|Downloads') ($names -join '; ')
 $shield=Items $o|?{$_.name -eq 'Raijin Bolt'}
 Act $o $shield; $panel=Panel $o 'Raijin Bolt'
 Check 'Shield toolbar action opens the owned panel' ($null -ne $panel) 'owned Shield HWND'
 $children=Items $panel;$bolt=$children|?{$_.name -eq 'Raijin Bolt is on'}
 Check 'Raijin Bolt exposes its one switch, checked and usable, on a blank tab' ($children.Count -eq 2 -and $bolt.role -eq 0x2C -and ($bolt.state -band 0x10) -and !($bolt.state -band 1) -and $bolt.action -eq 'Toggle' -and $bolt.desc) "state=$($bolt.state)"
 $close=$children|?{$_.name -eq 'Close'}
 $x,$y,$w,$h=[int[]]($close.loc -split ',')
 Check 'Raijin Bolt starts focus on its switch and Close has a hit-test location' ([NativeAccWin2]::Focus($panel.h) -eq $bolt.i -and [NativeAccWin2]::Hit($panel.h,$x+[int]($w/2),$y+[int]($h/2)) -eq $close.i) "focus=$([NativeAccWin2]::Focus($panel.h));switch=$($bolt.i);close=$($close.i)"
 Act $panel $close
 Check 'Shield Close invokes the shared dismissal action' (!(Panel $o 'Raijin Bolt')) 'no Shield HWND'
 Cmd $o "navigate-active:http://127.0.0.1:$port/a"
 for($i=0;$i -lt 20;$i++){
  $active=(Tabs $o)|?{$_.active -eq 'true'}
  if($active.loading -eq 'false' -and $active.document -ne '0' -and $active.document -eq $active.navigation -and (Items $o).name -contains 'Translate page'){break}
 }
 $shield=Items $o|?{$_.name -eq 'Raijin Bolt'}
 Act $o $shield; $panel=Panel $o 'Raijin Bolt'; $protect=(Items $panel)|?{$_.name -eq 'Raijin Bolt is on'}
 Check 'Raijin Bolt exposes its switch as a checked toggle on the committed site' ($protect.action -eq 'Toggle' -and ($protect.state -band 0x10) -and !((Items $panel).name -contains 'Allow pop-ups')) "state=$($protect.state)"
 Act $panel ((Items $panel)|?{$_.name -eq 'Close'})
 $dark=Items $o|?{$_.name -eq 'Website dark mode'}
 Act $o $dark; $panel=Panel $o 'Website dark mode'; $children=Items $panel
 Check 'dark mode toolbar action opens named site controls' ($dark.role -eq 0x2B -and $children.name -contains 'Exclude this website' -and $children.name -contains 'More dark mode settings') ($children.name -join ', ')
 $follow=$children|?{$_.name -eq 'Follow website'}
 [NativeAccWin2]::FocusChild($panel.h,$follow.i);Start-Sleep -Milliseconds 400
 Check 'a client can focus a dark mode toggle' ([NativeAccWin2]::Focus($panel.h) -eq $follow.i) "child=$($follow.i)"
 Act $panel $follow; $after=(Items $panel)|?{$_.name -eq 'Follow website'}
 Check 'dark mode action changes the checked state' ((($after.state -bxor $follow.state) -band 0x10) -ne 0) "before=$($follow.state) after=$($after.state)"
 Act $panel ((Items $panel)|?{$_.name -eq 'Close'})
 Cmd $o 'zoom:in'; $zoom=Items $o|?{$_.name -eq 'Page zoom, 110%'}
 Act $o $zoom; $panel=Panel $o 'Page zoom'; $children=Items $panel
 Check 'zoom exposes its buttons and live percentage as separate controls' (($children.name -join '|') -eq 'Zoom out|110%|Zoom in|Reset page zoom to 100%|Close' -and $children[1].role -eq 0x29) ($children.name -join ', ')
 $x,$y,$w,$h=[int[]]($children[2].loc -split ',')
 $seen=Uia-At ($x+[int]($w/2)) ($y+[int]($h/2))
 Check 'UI Automation sees the Zoom in button' ($seen -eq '50000|Zoom in') "uia=$seen"
 Act $panel $children[2]
 Check 'zoom action refreshes the accessible percentage in place' ((Items $panel).name -contains '120%') ((Items $panel).name -join ', ')
 [NativeAccWin2]::Hold($panel.h)
 Act $panel $children[3]
 Check 'accessible Reset closes the panel and resets the selected tab' (!(Panel $o 'Page zoom') -and ((Tabs $o)|?{$_.active -eq 'true'}).zoom -eq '100') 'reset'
 Cmd $o 'zoom:out'; $zoom=Items $o|?{$_.name -eq 'Page zoom, 90%'};Act $o $zoom
 $panel=Panel $o 'Page zoom'
 Check 'a retained accessibility provider rejects actions after its popup closes' ([NativeAccWin2]::RejectHeldAction(3) -and (Items $panel).name -contains '90%') 'stale provider'
 Act $panel ((Items $panel)|?{$_.name -eq 'Close'})
 if($AddressSuggestions){
  $expectedTab=((Tabs $o)|Where-Object active -eq 'true').id
  Cmd $o 'new-tab'
  Use-Foreground $o.p $o.h
  $edit=[NativeAccWin2]::GetDlgItem($o.h,1)
  if(!$edit){throw 'Owned address field is missing'}
  [void][NativeAccWin2]::PostMessageW($edit,0x0201,[IntPtr]1,[IntPtr]5)
  Start-Sleep -Milliseconds 200
  function Type-Suggestion($prefix,$key){
   if([W.U]::GetForegroundWindow() -ne $o.h){throw 'Owned browser lost foreground. No key was posted.'}
   [void][NativeAccWin2]::SendMessageW($edit,0x000C,[IntPtr]::Zero,[string]$prefix)
   [void][NativeAccWin2]::SendMessageW($edit,0x00B1,[IntPtr]$prefix.Length,[IntPtr]$prefix.Length)
   if([W.U]::GetForegroundWindow() -ne $o.h){throw 'Owned browser lost foreground. No key was posted.'}
   [void][NativeAccWin2]::PostMessageW($edit,0x0102,[IntPtr][int][char]$key,[IntPtr]1)
   Start-Sleep -Milliseconds 450
  }
  Type-Suggestion "127.0.0.1:$port/" 'a'
  $popup=[NativeAccWin2]::FindWindowExW([IntPtr]::Zero,[IntPtr]::Zero,'RaijinSuggestions','Address suggestions')
  $owner=0;[void][NativeAccWin2]::GetWindowThreadProcessId($popup,[ref]$owner)
  if($owner -ne $o.p.Id){throw 'Owned address suggestions did not open'}
  $items=Items @{h=$popup}
  $switch=$items|Where-Object {$_.action -eq 'Switch to tab'}|Select-Object -First 1
  Check 'MSAA lists named open-tab and web-search suggestions' ($null -ne $switch -and $switch.role -eq 0x22 -and $switch.name -like '*Switch to tab*' -and $items.action -contains 'Search the web') ($items.name -join ' | ')
  if([W.U]::GetForegroundWindow() -ne $o.h){throw 'Owned browser lost foreground. No key was posted.'}
  [void][NativeAccWin2]::PostMessageW($edit,0x0100,[IntPtr]0x28,[IntPtr]1)
  Start-Sleep -Milliseconds 200
  Check 'Down arrow moves the virtual focus to the first suggestion' ([NativeAccWin2]::Focus($popup) -eq 1) 'owned address-field input'
  [NativeAccWin2]::FocusChild($popup,$switch.i);Start-Sleep -Milliseconds 200
  $selected=(Items @{h=$popup})|Where-Object i -eq $switch.i
  Check 'the highlighted suggestion exposes both focus and selection' ([NativeAccWin2]::Focus($popup) -eq $switch.i -and ($selected.state -band 6) -eq 6) "id=$($switch.i) state=$($selected.state)"
  [NativeAccWin2]::Hold($popup)
  Type-Suggestion "127.0.0.1:$port/" 'a'
  Check 'an old suggestion provider cannot invoke a refreshed row' ([NativeAccWin2]::RejectHeldAction($switch.i)) 'updated result generation'
  $switch=(Items @{h=$popup})|Where-Object {$_.action -eq 'Switch to tab'}|Select-Object -First 1
  Act @{h=$popup} $switch
  $active=(Tabs $o)|Where-Object active -eq 'true'
  Check 'the suggestion action switches to the already-open tab' ($active.id -eq $expectedTab) "active=$($active.id) expected=$expectedTab"
 }
 Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running)){Stop-Owned $o}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned windows and loopback page. Cross-process MSAA names, roles, state, focus, hit testing and default actions. UI Automation point queries on a tab and popup button. Spoken output is outside the fixture.'}|ConvertTo-Json -Depth 6|Set-Content $Output
 Remove-Item $uiaScript -ErrorAction SilentlyContinue;Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
}
$checks|ForEach-Object {[pscustomobject]$_}|Format-Table name,success
