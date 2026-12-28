[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# The parked-History test uses the fault-injection build's clear-data fixture command.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh evidence output.'}
Add-Type -AssemblyName System.Drawing,Accessibility
$compat=if($PSVersionTable.PSVersion.Major -ge 6){@{CompilerOptions='/nowarn:1701'}}else{@{}}
Add-Type -ReferencedAssemblies Accessibility @compat @'
using System;using System.Text;using System.Runtime.InteropServices;using Accessibility;
[ComImport,Guid("00020400-0000-0000-C000-000000000046"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface ManagementDispatch {
 [PreserveSig]int GetTypeInfoCount(out uint count);
 [PreserveSig]int GetTypeInfo(uint index,uint locale,out IntPtr info);
 [PreserveSig]int GetIDsOfNames(ref Guid iid,[MarshalAs(UnmanagedType.LPArray,ArraySubType=UnmanagedType.LPWStr,SizeParamIndex=2)]string[] names,uint count,uint locale,[Out,MarshalAs(UnmanagedType.LPArray,SizeParamIndex=2)]int[] ids);
 [PreserveSig]int Invoke(int id,ref Guid iid,uint locale,ushort flags,ref System.Runtime.InteropServices.ComTypes.DISPPARAMS args,IntPtr result,IntPtr exception,IntPtr argError);
}
public static class ManagementProbe {
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")]static extern IntPtr TextMessage(IntPtr h,uint m,IntPtr w,StringBuilder l);
 [DllImport("user32.dll")]public static extern bool GetClientRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int height,bool repaint);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetWindowLongPtrW(IntPtr h,int index);
 [DllImport("user32.dll")]public static extern uint GetGuiResources(IntPtr h,uint flags);
 [DllImport("oleacc.dll")]static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid iid,[MarshalAs(UnmanagedType.Interface)]out object o);
 [StructLayout(LayoutKind.Sequential)]public struct R{public int L,T,Rt,B;}
 static string Class(IntPtr h){var b=new StringBuilder(128);GetClassNameW(h,b,128);return b.ToString();}
 public static IntPtr Owned(int pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&Class(h)=="RaijinNativeShell"){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Page(IntPtr main){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{if(Class(h)=="RaijinLibrary"&&IsWindowVisible(h)){if(found!=IntPtr.Zero)throw new Exception("Multiple visible library pages");found=h;}return true;},IntPtr.Zero);return found;}
 public static IntPtr VisibleControl(IntPtr main,int id){IntPtr found=IntPtr.Zero;EnumChildWindows(main,(h,l)=>{var control=GetDlgItem(h,id);if(control!=IntPtr.Zero&&IsWindowVisible(control)){found=control;return false;}return true;},IntPtr.Zero);return found;}
 public static string Text(IntPtr h){var b=new StringBuilder(2048);TextMessage(h,13,(IntPtr)b.Capacity,b);return b.ToString();}
 static IAccessible Accessible(IntPtr h){object o;var iid=new Guid("618736e0-3c3d-11cf-810c-00aa00389b71");if(AccessibleObjectFromWindow(h,0xFFFFFFFC,ref iid,out o)<0)throw new Exception("MSAA unavailable");return (IAccessible)o;}
 public static string RowName(IntPtr h,string needle){var a=Accessible(h);for(int i=1;i<=a.accChildCount;i++){var name=a.get_accName(i)??"";if(name.Contains(needle))return name;}return "";}
 // A list item may be a full accessible object; its action belongs to CHILDID_SELF on that object.
 public static void OpenRow(IntPtr h,string needle){var a=Accessible(h);for(int i=1;i<=a.accChildCount;i++){if((a.get_accName(i)??"").Contains(needle)){IAccessible child=null;try{child=a.get_accChild(i) as IAccessible;}catch(COMException e){if((uint)e.ErrorCode!=0x80020003)throw;}try{if(child!=null){child.accDoDefaultAction(0);}else{a.accDoDefaultAction(i);}return;}catch(COMException e){string action="";try{action=(child??a).get_accDefaultAction(child!=null?0:i);}catch(COMException){}throw new Exception("List row default action failed; fullChild="+(child!=null)+" action="+action+" HRESULT="+e.ErrorCode.ToString("X8"),e);}}}throw new Exception("Accessible row missing");}
 public static void DispatchOpenRow(IntPtr h,string needle){var a=Accessible(h);for(int i=1;i<=a.accChildCount;i++){if((a.get_accName(i)??"").Contains(needle)){var dispatch=(ManagementDispatch)a;var iid=Guid.Empty;var ids=new int[1];Marshal.ThrowExceptionForHR(dispatch.GetIDsOfNames(ref iid,new[]{"accDoDefaultAction"},1,0,ids));var value=Marshal.AllocCoTaskMem(24);try{Marshal.GetNativeVariantForObject(i,value);var args=new System.Runtime.InteropServices.ComTypes.DISPPARAMS{rgvarg=value,cArgs=1};Marshal.ThrowExceptionForHR(dispatch.Invoke(ids[0],ref iid,0,1,ref args,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero));return;}finally{Marshal.FreeCoTaskMem(value);}}}throw new Exception("Dispatch row missing");}
 static IAccessible retainedRowList;static int retainedChild;
 public static void CacheRowAction(IntPtr h,string needle){retainedRowList=Accessible(h);for(int i=1;i<=retainedRowList.accChildCount;i++){if((retainedRowList.get_accName(i)??"").Contains(needle)){retainedChild=i;return;}}throw new Exception("Retained row missing");}
 public static bool OldRowActionRejected(bool release){try{retainedRowList.accDoDefaultAction(retainedChild);return false;}catch(COMException){return true;}catch(ArgumentException){return true;}finally{if(release){Marshal.ReleaseComObject(retainedRowList);retainedRowList=null;}}}
 public static void Click(IntPtr h,int x,int y){var pt=(IntPtr)((y<<16)|(x&65535));PostMessageW(h,0x201,(IntPtr)1,pt);PostMessageW(h,0x202,IntPtr.Zero,pt);}
}
'@
$work=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-management-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($work)
$checks=[Collections.Generic.List[object]]::new();$running=[Collections.Generic.List[object]]::new();$failure=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
function Cmd($o,$text){$path=Join-Path $o.data "native-commands-$($o.p.Id).txt";[IO.File]::WriteAllText(($path+'.tmp'),$text);Move-Item -LiteralPath ($path+'.tmp') -Destination $path -Force;for($i=0;$i -lt 100 -and (Test-Path $path);$i++){Start-Sleep -Milliseconds 100};if(Test-Path $path){throw "Command not taken: $text"};Start-Sleep -Milliseconds 200}
function State($o){Cmd $o state;$lines=@(Get-Content (Join-Path $o.data native-library-state.txt));$m=@{};foreach($line in $lines[1..2]){foreach($part in $line -split ';'){$k,$v=$part -split '=',2;$m[$k]=$v}};$m}
function Tabs($o){Cmd $o state;@(Get-Content (Join-Path $o.data native-state.txt)|Where-Object {$_ -like 'tab=*'})}
function Start-Owned($private){$data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data);$launchArgs=@('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home');if($private){$launchArgs+='--inprivate'};$p=Start-Process $NativeExe -ArgumentList $launchArgs -PassThru;$o=@{p=$p;data=$data;main=[IntPtr]::Zero};$running.Add($o);for($i=0;$i -lt 100 -and !(Test-Path (Join-Path $data profile-checks.txt));$i++){Start-Sleep -Milliseconds 150};Cmd $o state;$o.main=[ManagementProbe]::Owned($p.Id);if(!$o.main){throw 'Owned main window unavailable.'};$o}
function Stop-Owned($o){Stop-NativeFixture $o.p $o.data;[void]$o.p.WaitForExit(15000);[void]$running.Remove($o)}
function Capture($o,$name){$r=[ManagementProbe+R]::new();[void][ManagementProbe]::GetWindowRect($o.main,[ref]$r);$bmp=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T);$g=[Drawing.Graphics]::FromImage($bmp);try{$dc=$g.GetHdc();try{[void][ManagementProbe]::PrintWindow($o.main,$dc,2)}finally{$g.ReleaseHdc($dc)};$bmp.Save([IO.Path]::ChangeExtension($Output,$name+'.png'))}finally{$g.Dispose();$bmp.Dispose()}}
$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();$port=$l.LocalEndpoint.Port;$l.Stop();$base="http://127.0.0.1:$port"
$server=Start-Job -ArgumentList $port -ScriptBlock{param($port);$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,$port);$l.Start();try{while($true){if(!$l.Pending()){Start-Sleep -Milliseconds 15;continue};$c=$l.AcceptTcpClient();$c.ReceiveTimeout=1000;try{$s=$c.GetStream();$s.ReadTimeout=2000;$r=[IO.StreamReader]::new($s);[void]$r.ReadLine();while($r.ReadLine()){};$b=[Text.Encoding]::UTF8.GetBytes('<!doctype html><title>Owned management fixture</title>');$h=[Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: text/html`r`nContent-Length: $($b.Length)`r`nConnection: close`r`n`r`n");$s.Write($h,0,$h.Length);$s.Write($b,0,$b.Length)}catch{}finally{$c.Dispose()}}}finally{$l.Stop()}}
try{
 $data=Join-Path $work data;[void][IO.Directory]::CreateDirectory($data)
 [IO.File]::WriteAllText((Join-Path $data native-preferences.v1),"RaijinNativePreferences=10`nsavePasswords=true`nautofill=true`nstrictTracking=false`nonlineReputation=false`nhttpsFirst=false`nquietNotifications=true`nremoveTracking=true`nwebsiteMode=Light`ndarkFrom=20:00`nlightFrom=07:00`nsearchEngine=Google`nverticalTabs=true`nrestoreSession=false`ntheme=Midnight`nsidebarWidth=252`nsidebarVisible=true`nclearSiteOnStartup=false`nclearCacheOnStartup=false`nhistoryDays=0`n")
 $now=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds();$bookmarks="RaijinNativeBookmarks=1`n";$history="RaijinNativeHistory=2`n"
 foreach($i in 0..149){$n=$i.ToString('000');$bookmarks+="$base/saved/$n`t$($now-$i)`tGroup $($i%3)`tSaved & page $n`n"}
 foreach($i in 0..119){$n=$i.ToString('000');$history+="$base/history/$n`t$($now-$i)`tVisited & page $n`n"}
 [IO.File]::WriteAllText((Join-Path $data native-bookmarks.v1),$bookmarks);[IO.File]::WriteAllText((Join-Path $data native-history.v1),$history)
 $o=Start-Owned $false;Cmd $o 'library:bookmarks';Capture $o saved;$saved=State $o;$page=[ManagementProbe]::Page($o.main);$list=[ManagementProbe]::GetDlgItem($page,302)
 $dpi=[ManagementProbe]::GetDpiForWindow($o.main)/96.0
 Check 'Bookmarks has usable search and actual owner-drawn native rows' ($saved.rows -eq '150' -and [int]$saved.searchWidth -ge [int](130*$dpi) -and [Math]::Abs([int]$saved.searchHeight/$dpi-22) -lt 1 -and [int]$saved.draws -gt 0 -and ([ManagementProbe]::GetWindowLongPtrW($list,-16).ToInt64() -band 0x400) -ne 0 -and [int64][ManagementProbe]::SendMessageW($list,0x1004,[IntPtr]::Zero,[IntPtr]::Zero) -eq 150) ($saved|ConvertTo-Json -Compress)
 Check 'Saved exposes its title, exact address and folder to native accessibility' (([ManagementProbe]::RowName($list,'Saved & page 000')).Contains("$base/saved/000") -and ([ManagementProbe]::RowName($list,'Saved & page 000')).Contains('Group 0')) 'actual MSAA list item name'
 $beforeSelect=(Tabs $o).Count
 [ManagementProbe]::Click($list,[int](60*$dpi),[int](108*$dpi));Start-Sleep -Milliseconds 200
 $afterSelect=(Tabs $o).Count;$picked=State $o
 Check 'a bookmark click selects the row without opening a tab' ($afterSelect -eq $beforeSelect -and $picked.selected -eq 'Some(1)') ($picked|ConvertTo-Json -Compress)
 Check 'the Library menu marks Bookmarks and lists the other pages' ([int64][ManagementProbe]::SendMessageW([ManagementProbe]::GetDlgItem($page,331),0xF0,[IntPtr]::Zero,[IntPtr]::Zero) -eq 1 -and [ManagementProbe]::Text([ManagementProbe]::GetDlgItem($page,330)) -like 'History*' -and [ManagementProbe]::IsWindowVisible([ManagementProbe]::GetDlgItem($page,334))) 'side menu state'
 $folders=[ManagementProbe]::GetDlgItem($page,312);$compact=[ManagementProbe]::GetDlgItem($page,314)
 $folderId=if([ManagementProbe]::IsWindowVisible($folders)){312}else{314}
 $folderControl=if($folderId -eq 312){$folders}else{$compact}
 $folderSelect=if($folderId -eq 312){0x186}else{0x14E}
 [void][ManagementProbe]::SendMessageW($folderControl,$folderSelect,[IntPtr]1,[IntPtr]::Zero)
 [void][ManagementProbe]::SendMessageW($page,0x111,[IntPtr](65536+$folderId),$folderControl)
 Check 'the native folder selector limits the list to the selected folder' ((State $o).rows -eq '50') 'one of three equally sized folders'
 [void][ManagementProbe]::SendMessageW($folderControl,$folderSelect,[IntPtr]::Zero,[IntPtr]::Zero)
 [void][ManagementProbe]::SendMessageW($page,0x111,[IntPtr](65536+$folderId),$folderControl)
 Check 'All bookmarks restores the full list' ((State $o).rows -eq '150') 'folder and search remain independent'
 [void][ManagementProbe]::SendMessageW($list,0x1014,[IntPtr]::Zero,[IntPtr]([int](20*82*$dpi)));$scrolled=State $o
 Check 'native card rows scroll' ([int]$scrolled.top -gt 0) "top=$($scrolled.top)"
 Check 'Bookmarks has no links to the other management pages' (@(980..984 | Where-Object {[ManagementProbe]::GetDlgItem($page,$_) -ne [IntPtr]::Zero}).Count -eq 0) 'no cross-page controls'
 Cmd $o 'library:history'
 Capture $o history;$hist=State $o;$historyPage=[ManagementProbe]::Page($o.main);$historyList=[ManagementProbe]::GetDlgItem($historyPage,302)
 Check 'History opens directly without links to other management pages' ($hist.kind -eq 'history' -and @(980..984 | Where-Object {[ManagementProbe]::GetDlgItem($historyPage,$_) -ne [IntPtr]::Zero}).Count -eq 0) 'direct native page'
 Check 'history rows expose their visit day through MSAA' (([ManagementProbe]::RowName($historyList,'Visited & page 000')) -match '(Today|Yesterday|\d{4})') 'local calendar date on the accessible row'
 Cmd $o 'library:downloads';Capture $o emptyDownloads;$dl=State $o
 Check 'each management page retains its own tab and address' ((Tabs $o).Count -eq 4 -and $hist.tab -ne $saved.tab -and $dl.tab -ne $hist.tab -and $dl.pages -eq '3' -and [ManagementProbe]::Text([ManagementProbe]::GetDlgItem($o.main,1)) -eq 'raijin://downloads') ($dl|ConvertTo-Json -Compress)
 Check 'empty Downloads hides the table and shows its empty-state message' ($dl.rows -eq '0' -and $dl.note -eq 'No downloads yet.' -and ![ManagementProbe]::IsWindowVisible([ManagementProbe]::GetDlgItem([ManagementProbe]::Page($o.main),302))) ($dl|ConvertTo-Json -Compress)
 Cmd $o 'library:bookmarks';$back=State $o
 Check 'returning to Saved retains the original page and list scroll position' ($back.tab -eq $saved.tab -and $back.top -eq $scrolled.top -and $back.visible -eq 'true') ($back|ConvertTo-Json -Compress)
 Cmd $o 'library-filter:/saved/042';$filtered=State $o;$list=[ManagementProbe]::GetDlgItem([ManagementProbe]::Page($o.main),302)
 Check 'filtering a card list resets scrolling and narrows the actual native list' ($filtered.rows -eq '1' -and $filtered.top -eq '0' -and [int64][ManagementProbe]::SendMessageW($list,0x1004,[IntPtr]::Zero,[IntPtr]::Zero) -eq 1) ($filtered|ConvertTo-Json -Compress)
 $before=(Tabs $o).Count;try{[ManagementProbe]::OpenRow($list,'Saved & page 042')}catch{Cmd $o state;Capture $o 'accessible-action-error';$afterError=(Tabs $o).Count;$address=[ManagementProbe]::Text([ManagementProbe]::GetDlgItem($o.main,1));throw "Accessible row action failed: $($_.Exception.Message); tabsBefore=$before tabsAfter=$afterError address=$address"};Start-Sleep -Milliseconds 800;$tabs=Tabs $o
 Check 'the standard accessible row action opens exactly one correct tab' ($tabs.Count -eq $before+1 -and $tabs[-1] -like '*active=true*' -and [ManagementProbe]::Text([ManagementProbe]::GetDlgItem($o.main,1)) -eq "$base/saved/042") ($tabs -join ' ')
 Cmd $o 'library:bookmarks';Check 'reopening Saved retains its filter' ((State $o).rows -eq '1') 'same native page and query'
 $beforeDispatch=(Tabs $o).Count;[ManagementProbe]::DispatchOpenRow($list,'Saved & page 042');Start-Sleep -Milliseconds 500;$dispatchTabs=Tabs $o
 Check 'the dispatch accessibility action opens exactly one correct tab' ($dispatchTabs.Count -eq $beforeDispatch+1 -and [ManagementProbe]::Text([ManagementProbe]::GetDlgItem($o.main,1)) -eq "$base/saved/042") 'IDispatch name resolution and Invoke'
 Cmd $o 'library:bookmarks'

 Cmd $o 'library-filter:';$page=[ManagementProbe]::Page($o.main);$list=[ManagementProbe]::GetDlgItem($page,302);$rect=[ManagementProbe+R]::new();[void][ManagementProbe]::GetClientRect($list,[ref]$rect)
 [ManagementProbe]::Click($list,$rect.Rt-[int](32*$dpi),[int](37*$dpi));Start-Sleep -Milliseconds 300;$removed=State $o # the row's own Remove button (Library hub, 2026-12-07)
 Check 'the row Remove button removes the correct saved entry' ($removed.rows -eq '149' -and !(Get-Content (Join-Path $data native-bookmarks.v1) -Raw).Contains("$base/saved/000`t")) ($removed|ConvertTo-Json -Compress)
 $gdiBefore=[ManagementProbe]::GetGuiResources($o.p.Handle,0);foreach($i in 1..3){foreach($kind in 'history','downloads','bookmarks'){Cmd $o "library:$kind"}};$gdiAfter=[ManagementProbe]::GetGuiResources($o.p.Handle,0)
 Check 'repeated management-page switches reuse pages and release GDI objects' ($gdiAfter -le $gdiBefore+2 -and (State $o).pages -eq '3') "before=$gdiBefore after=$gdiAfter"
 $outer=[ManagementProbe+R]::new();[void][ManagementProbe]::GetWindowRect($o.main,[ref]$outer);[void][ManagementProbe]::MoveWindow($o.main,$outer.L,$outer.T,735,600,$true);Start-Sleep -Milliseconds 300;$small=State $o
 Check 'narrow bookmarks uses the compact folder picker and keeps search usable' ([ManagementProbe]::IsWindowVisible($compact) -and ![ManagementProbe]::IsWindowVisible([ManagementProbe]::GetDlgItem([ManagementProbe]::Page($o.main),330)) -and [int]$small.searchWidth -ge [int](130*$dpi)) ($small|ConvertTo-Json -Compress)
 Capture $o narrowBookmarks
 [void][ManagementProbe]::MoveWindow($o.main,$outer.L,$outer.T,$outer.Rt-$outer.L,$outer.B-$outer.T,$true)
 [ManagementProbe]::CacheRowAction($list,'Saved & page 043')
 Cmd $o 'library:downloads';$beforeHidden=(Tabs $o).Count;$hiddenRejected=[ManagementProbe]::OldRowActionRejected($false)
 Check 'a retained accessible action cannot open a hidden management page' ($hiddenRejected -and (Tabs $o).Count -eq $beforeHidden) 'inactive page identity rejected'
 Cmd $o 'close:1';$closed=State $o
 Check 'closing Saved leaves History and Downloads intact and visible' ($closed.pages -eq '2' -and $closed.kind -eq 'downloads' -and $closed.visible -eq 'true') ($closed|ConvertTo-Json -Compress)
 $beforeOldAction=(Tabs $o).Count;$rejected=[ManagementProbe]::OldRowActionRejected($true);Start-Sleep -Milliseconds 150
 Check 'a retained accessible action cannot open a row after its page closes' ($rejected -and (Tabs $o).Count -eq $beforeOldAction) 'closed page identity rejected'

 Cmd $o 'clear-data:4096'
 for($i=0;$i -lt 60;$i++){Cmd $o state;if((Get-Content (Join-Path $data native-tools-state.txt) -Raw).Contains('clearData=cleared:4096:')){break};Start-Sleep -Milliseconds 100}
 Check 'clearing history refreshes a parked History list before it is reopened' ([int64][ManagementProbe]::SendMessageW($historyList,0x1004,[IntPtr]::Zero,[IntPtr]::Zero) -eq 0 -and !(Get-Content (Join-Path $data native-history.v1) -Raw).Contains('/history/')) 'native hidden list and persisted history cleared'
 $page=[ManagementProbe]::Page($o.main)
 Check 'Downloads has no links to the other management pages' (@(980..984 | Where-Object {[ManagementProbe]::GetDlgItem($page,$_) -ne [IntPtr]::Zero}).Count -eq 0) 'no cross-page controls'
 Cmd $o settings
 Capture $o settings
 Check 'Settings shows categories without management shortcuts' (@(980..984 | Where-Object {[ManagementProbe]::VisibleControl($o.main,$_) -ne [IntPtr]::Zero}).Count -eq 0 -and [ManagementProbe]::VisibleControl($o.main,323) -eq [IntPtr]::Zero -and [ManagementProbe]::Text([ManagementProbe]::VisibleControl($o.main,406)) -eq 'About Raijin') 'no management links or Downloads category'
 $startup=[ManagementProbe]::VisibleControl($o.main,402)
 [void][ManagementProbe]::SendMessageW($startup,0xF5,[IntPtr]::Zero,[IntPtr]::Zero)
 Cmd $o state
 Check 'Settings has native category buttons' ($startup -ne [IntPtr]::Zero -and (Get-Content (Join-Path $data native-settings-state.txt) -Raw) -match ';section=2;page=settings;') 'native Settings page and Startup category opened'
 Cmd $o 'ext-dialog'
 Check 'Extensions opens directly without other page links' (@(980..984 | Where-Object {[ManagementProbe]::VisibleControl($o.main,$_) -ne [IntPtr]::Zero}).Count -eq 0 -and [ManagementProbe]::VisibleControl($o.main,975) -ne [IntPtr]::Zero) 'native Extensions manager and no cross-page controls'
 Capture $o extensions
 Check 'Extensions shows separate built-in protection and installed extension sections' (([ManagementProbe]::Text([ManagementProbe]::VisibleControl($o.main,973))) -eq 'Raijin Bolt' -and [ManagementProbe]::VisibleControl($o.main,975) -ne [IntPtr]::Zero) 'actual native headings'
 $beforePrivate=(Get-FileHash (Join-Path $data native-bookmarks.v1)).Hash;$normalHistory=(Get-FileHash (Join-Path $data native-history.v1)).Hash
 $pv=Start-Owned $true;Cmd $pv 'library:history';$privateHistory=State $pv;Cmd $pv 'library:bookmarks';Cmd $pv 'library-remove:0';Cmd $pv 'library:downloads';$privateDownloads=State $pv
 Check 'private pages isolate history, saved-page edits and download history' ($privateHistory.rows -eq '0' -and $privateDownloads.rows -eq '0' -and (Get-FileHash (Join-Path $data native-bookmarks.v1)).Hash -eq $beforePrivate -and (Get-FileHash (Join-Path $data native-history.v1)).Hash -eq $normalHistory) 'normal files remain byte-identical'
 Stop-Owned $pv;Stop-Owned $o
}catch{$failure=$_.Exception.Message;throw}finally{
 foreach($o in @($running.ToArray())){Stop-Owned $o};Stop-Job $server -ErrorAction SilentlyContinue;Remove-Job $server -Force -ErrorAction SilentlyContinue
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;checks=$checks.ToArray();failure=$failure;scope='Owned loopback/disposable normal-private data. Actual native list owner-draw and MSAA, per-page lifetime, filtering, scrolling, row opening/removal, resize and GDI resource checks. Directed messages target owned controls; no global input or personal profiles. Captures need visual review; physical screen-reader speech/full pixel parity not proven.'}|ConvertTo-Json -Depth 7|Set-Content $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success
