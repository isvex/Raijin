[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class NativeControlsProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr LoadLibraryExW(string f,IntPtr z,uint flags);
 [DllImport("kernel32.dll",SetLastError=true)]static extern IntPtr FindResourceW(IntPtr m,IntPtr name,IntPtr type);
 [DllImport("kernel32.dll")]static extern IntPtr LoadResource(IntPtr m,IntPtr r);
 [DllImport("kernel32.dll")]static extern IntPtr LockResource(IntPtr r);
 [DllImport("kernel32.dll")]static extern uint SizeofResource(IntPtr m,IntPtr r);
 [DllImport("kernel32.dll")]static extern bool FreeLibrary(IntPtr m);
 public static string Manifest(string path){var m=LoadLibraryExW(path,IntPtr.Zero,2);if(m==IntPtr.Zero)throw new Exception("Load datafile "+Marshal.GetLastWin32Error());try{var r=FindResourceW(m,(IntPtr)1,(IntPtr)24);if(r==IntPtr.Zero)throw new Exception("RT_MANIFEST/1 "+Marshal.GetLastWin32Error());var b=new byte[SizeofResource(m,r)];Marshal.Copy(LockResource(LoadResource(m,r)),b,0,b.Length);return Encoding.UTF8.GetString(b);}finally{FreeLibrary(m);}}
 static string Class(IntPtr h){var b=new StringBuilder(256);GetClassNameW(h,b,256);return b.ToString();}
 public static IntPtr Owned(int pid,string cls){var a=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h)&&Class(h)==cls)a.Add(h);return true;},IntPtr.Zero);if(a.Count>1)throw new Exception("Ambiguous owned "+cls);return a.Count==0?IntPtr.Zero:a[0];}
 public static string[] Classes(IntPtr h){var a=new List<string>();EnumChildWindows(h,(c,l)=>{if(IsWindowVisible(c))a.Add(Class(c));return true;},IntPtr.Zero);return a.ToArray();}
}
'@
$checks=[Collections.Generic.List[object]]::new();$captures=[Collections.Generic.List[object]]::new();$p=$null;$data=$null;$failure=$null
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-controls-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$outDir=[IO.Path]::GetFullPath((Split-Path $Output));[void][IO.Directory]::CreateDirectory($outDir)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($text){$f=Join-Path $data ('native-commands-'+$p.Id+'.txt');[IO.File]::WriteAllText($f,$text);for($i=0;$i -lt 100 -and (Test-Path $f);$i++){if($p.HasExited){throw 'Fixture exited'};Start-Sleep -Milliseconds 100};if(Test-Path $f){throw "Command timeout: $text"};Start-Sleep -Milliseconds 250}
function Owned($cls){for($i=0;$i -lt 80;$i++){$h=[NativeControlsProbe]::Owned($p.Id,$cls);if($h -ne 0){return $h};if($p.HasExited){throw 'Fixture exited before window'};Start-Sleep -Milliseconds 150};throw "Missing owned $cls"}
function Save-ControlWindow($h,$name){$r=[NativeControlsProbe+R]::new();if(![NativeControlsProbe]::GetWindowRect($h,[ref]$r)){throw 'Window bounds unavailable'};$b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($b);try{$dc=$g.GetHdc();try{if(![NativeControlsProbe]::PrintWindow($h,$dc,2)){throw 'PrintWindow failed'}}finally{$g.ReleaseHdc($dc)};$file=Join-Path $outDir ($name+'.png');$b.Save($file);$captures.Add(@{file=$file;classes=@([NativeControlsProbe]::Classes($h))})}finally{$g.Dispose();$b.Dispose()}}
function Close-Dialog($h){[void][NativeControlsProbe]::PostMessageW($h,0x10,[IntPtr]::Zero,[IntPtr]::Zero);for($i=0;$i -lt 50 -and [NativeControlsProbe]::IsWindow($h);$i++){Start-Sleep -Milliseconds 100};if([NativeControlsProbe]::IsWindow($h)){throw 'Owned dialog did not close'}}
function Ready {for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){if($p.HasExited){throw 'Fixture exited during startup'};Start-Sleep -Milliseconds 200};Cmd state;if(!(Test-Path (Join-Path $data native-cue-state.txt))){throw 'Missing cue readback; check executable identity'}}
$themes=@('Charge','Thunder','Raijū','Arashi','Inazuma','Oni','Cloud','Fūjin','Washi','Sakura')
try{
 $xml=[xml][NativeControlsProbe]::Manifest([IO.Path]::GetFullPath($NativeExe));$ns=[Xml.XmlNamespaceManager]::new($xml.NameTable);$ns.AddNamespace('a','urn:schemas-microsoft-com:asm.v1');$dep=$xml.SelectSingleNode('//a:dependency/a:dependentAssembly/a:assemblyIdentity',$ns)
 Check 'embedded RT_MANIFEST/1 declares Common Controls v6' ($dep.name -eq 'Microsoft.Windows.Common-Controls' -and $dep.version -eq '6.0.0.0' -and $dep.publicKeyToken -eq '6595b64144ccf1df') $dep.OuterXml
 # Fresh welcome, preview only; no import or permission action is selected.
 $data=Join-Path $work welcome;[void][IO.Directory]::CreateDirectory($data);$p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home','--test-welcome') -PassThru;$w=Owned 'RaijinWelcome' # The seven-page welcome (ADR 0060): page 2 offers the first three themes as owner-drawn cards
 [void][NativeControlsProbe]::SendMessageW([NativeControlsProbe]::GetDlgItem($w,11),0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 400
 foreach($i in 0..($themes.Count-1)){$radio=[NativeControlsProbe]::GetDlgItem($w,100+$i);Check "welcome theme choice exists: $($themes[$i])" ($radio -ne 0 -and [NativeControlsProbe]::IsWindowVisible($radio)) (100+$i);[void][NativeControlsProbe]::SendMessageW($radio,0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Start-Sleep -Milliseconds 300;Save-ControlWindow $w "theme-$i-welcome"}
 [void][NativeControlsProbe]::SendMessageW([NativeControlsProbe]::GetDlgItem($w,13),0xF5,[IntPtr]::Zero,[IntPtr]::Zero);Ready;Stop-NativeFixture $p $data;$p=$null
 foreach($i in 0..($themes.Count-1)){
  $data=Join-Path $work "theme-$i";[void][IO.Directory]::CreateDirectory($data)
  [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=9`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=true`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=Light`ndarkFrom=20:00`nlightFrom=07:00`nsearchEngine=Google`nverticalTabs=false`nrestoreSession=false`ntheme=$($themes[$i])`nsidebarWidth=252`nsidebarVisible=true`n",[Text.UTF8Encoding]::new($false))
  $p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;Ready;$main=Owned 'RaijinNativeShell'
  $p.Refresh();$versions=@($p.Modules|Where-Object {$_.ModuleName -ieq 'comctl32.dll'}|ForEach-Object {$_.FileVersionInfo.FileMajorPart});Check "v6 loaded: $($themes[$i])" ($versions -contains 6) ($versions -join ',')
  $cue=Get-Content (Join-Path $data native-cue-state.txt) -Raw;Check "address cue readback: $($themes[$i])" ($cue.Contains('address=')) -and -not $cue.Contains('address=Search') $cue;Save-ControlWindow $main "theme-$i-address"
  Cmd settings;Save-ControlWindow $main "theme-$i-settings-top";Cmd 'settings-scroll:550';Save-ControlWindow $main "theme-$i-settings-middle";Cmd 'settings-scroll:1200';Save-ControlWindow $main "theme-$i-settings-bottom";Cmd close-settings
  foreach($kind in @('bookmarks','history','downloads')){Cmd "library:$kind";Cmd state;$cue=Get-Content (Join-Path $data native-cue-state.txt) -Raw;Check "$kind search cue readback: $($themes[$i])" ($cue.Contains(('library='+@{bookmarks='Search bookmarks';history='Search history';downloads='Search download history'}[$kind]))) $cue;Save-ControlWindow $main "theme-$i-$kind"}
  Cmd 'ext-dialog';Save-ControlWindow $main "theme-$i-extensions-page";Cmd 'ext-close'
  foreach($command in @('palette:commands','import-dialog','translate-dialog','privacy-dialog:passwords','privacy-dialog:data','space-dialog:0','media-dialog')){
   Cmd $command;$d=Owned '#32770';Start-Sleep -Milliseconds 250
   if($i -eq 0 -and $command -eq 'media-dialog'){
    $unused=@(701..706 | Where-Object {[NativeControlsProbe]::IsWindowVisible([NativeControlsProbe]::GetDlgItem($d,$_))})
    $message=[NativeControlsProbe]::IsWindowVisible([NativeControlsProbe]::GetDlgItem($d,707))
    $close=[NativeControlsProbe]::IsWindowVisible([NativeControlsProbe]::GetDlgItem($d,2))
    Check 'empty Media controls shows its message and Close without unavailable playback controls' ($unused.Count -eq 0 -and $message -and $close) "visible playback controls=$($unused.Count)"
   }
   Save-ControlWindow $d ("theme-$i-"+($command -replace '[^a-z0-9]','_'));Close-Dialog $d
  }
  Stop-NativeFixture $p $data;$p=$null
 }
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p){$d=[NativeControlsProbe]::Owned($p.Id,'#32770');if($d -ne 0){Close-Dialog $d};Stop-NativeFixture $p $data}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure;captures=$captures.ToArray();scope='Owned disposable profiles; embedded resource, loaded DLL version and in-process edit cue readbacks. Five-theme control captures via PrintWindow; theme previews only, modal dialogs closed without applying/importing/consenting. Captures need visual review; API readbacks alone do not prove appearance, physical screen-reader speech or DWM backdrop parity.'}|ConvertTo-Json -Depth 6|Set-Content $Output
}
