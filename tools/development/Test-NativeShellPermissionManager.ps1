[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe,[Parameter(Mandatory)][string]$Output)
# Site permission manager (raijin://privacy -> "Manage all site permissions…", test command permission-manager): the real modal dialog lists every saved
# block, adds one from a typed site and a chosen permission, removes selected and all blocks, rejects an insecure site, and what it saves survives a restart.
# Owned disposable profile; only the dialog's own controls receive messages; no page, no network.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if(Test-Path $Output){throw 'Use fresh output.'}
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;using System.Text;
public static class PmDlg{
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,string l);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static string Text(IntPtr h){var t=new StringBuilder(1024);GetWindowTextW(h,t,1024);return t.ToString();}
 public static string ItemText(IntPtr list,int i){var n=(int)SendMessageW(list,0x018A,(IntPtr)i,IntPtr.Zero);var sb=new StringBuilder(n+2);SendMessageW2(list,0x0189,i,sb);return sb.ToString();}
 [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageW")]static extern IntPtr SendMessageW2(IntPtr h,uint m,int w,StringBuilder l);
 public static IntPtr Find(int pid,string title){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);if(p==pid&&c.ToString()=="#32770"&&Text(h)==title){f=h;return false;}return true;},IntPtr.Zero);return f;}
}
"@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$p=$null
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value="$value"});if(!$ok){throw "Failed: $name ($value)"}}
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-permission-manager-'+[guid]::NewGuid().ToString('N').Substring(0,8));[void][IO.Directory]::CreateDirectory($data)
$prefs=Join-Path $data 'native-preferences.v1'
function Cmd($v,[int]$sec=10){$f=Join-Path $data "native-commands-$($p.Id).txt";[IO.File]::WriteAllText($f,$v);for($i=0;$i -lt $sec*10 -and (Test-Path $f);$i++){Start-Sleep -Milliseconds 100}}
function Launch{$script:p=Start-Process $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file','--test-eager-home') -PassThru;for($i=0;$i -lt 80;$i++){Start-Sleep -Milliseconds 250;try{Cmd 'state' 2;if(Test-Path (Join-Path $data security-checks.txt)){break}}catch{}};Start-Sleep 1}
function Wait-Dlg($sec=10,$title='Site permissions'){$h=[IntPtr]::Zero;for($i=0;$i -lt $sec*10 -and $h -eq [IntPtr]::Zero;$i++){$h=[PmDlg]::Find($p.Id,$title);if($h -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}};$h}
function Gone($sec=8){for($i=0;$i -lt $sec*10;$i++){if([PmDlg]::Find($p.Id,'Site permissions') -eq [IntPtr]::Zero){return $true};Start-Sleep -Milliseconds 100};$false}
function Item($d,$id){[PmDlg]::GetDlgItem($d,$id)}
# WM_COMMAND/BN_CLICKED to the dialog, as the button itself sends it: BM_CLICK is documented to be dropped when the dialog is not the active
# window (another window took activation once during a parallel run: the click was ignored and the status still showed the previous action).
function Click($d,$id){[void][PmDlg]::SendMessageW($d,0x0111,[IntPtr]$id,(Item $d $id));Start-Sleep -Milliseconds 400}
function SetSite($d,$text){[void][PmDlg]::SendMessageW((Item $d 605),0x0C,[IntPtr]::Zero,[string]$text)}
function Choose($d,$i){[void][PmDlg]::SendMessageW((Item $d 606),0x14E,[IntPtr]$i,[IntPtr]::Zero)}
function ListItems($d){$l=Item $d 602;$n=[int][PmDlg]::SendMessageW($l,0x018B,[IntPtr]::Zero,[IntPtr]::Zero);@(0..($n-1)|?{$n -gt 0}|%{[PmDlg]::ItemText($l,$_)})}
function Status($d){[PmDlg]::Text((Item $d 603))}
function Saved{if(Test-Path $prefs){@(Get-Content $prefs|?{$_ -like "blocked`t*"})}else{@()}}
function Select-Rows($d,$indexes){$l=Item $d 602;[void][PmDlg]::SendMessageW($l,0x0185,[IntPtr]::Zero,[IntPtr](-1));foreach($i in $indexes){[void][PmDlg]::SendMessageW($l,0x0185,[IntPtr]1,[IntPtr]$i)};[void][PmDlg]::SendMessageW($d,0x0111,[IntPtr](602 -bor (1 -shl 16)),$l);Start-Sleep -Milliseconds 300}
try{
 Launch
 Cmd 'permission-manager';$d=Wait-Dlg
 Check 'the manager opens as its own dialog' ($d -ne [IntPtr]::Zero) 'Site permissions'
 Check 'it starts empty and says every site asks' ((ListItems $d).Count -eq 0 -and (Status $d) -like 'No saved blocks.*') (Status $d)
 Check 'Remove selected and Remove all are off with nothing to remove' (![PmDlg]::IsWindowEnabled((Item $d 608)) -and ![PmDlg]::IsWindowEnabled((Item $d 609))) 'disabled'
 # Add three blocks: example.com camera, example.com location, news.test microphone
 SetSite $d 'example.com';Choose $d 0;Click $d 607
 SetSite $d 'https://Example.com/some/page';Choose $d 2;Click $d 607
 SetSite $d 'news.test';Choose $d 1;Click $d 607
 $items=ListItems $d
 Check 'blocks added from a typed site and a chosen permission are listed by site' ($items.Count -eq 3 -and $items[0] -eq "https://example.com  $([char]0x2014)  camera" -and $items[1] -eq "https://example.com  $([char]0x2014)  location" -and $items[2] -eq "https://news.test  $([char]0x2014)  microphone") ($items -join ' | ')
 Check 'the status line counts blocks and sites' ((Status $d) -like '*3 saved blocks on 2 sites.') (Status $d)
 $s=Saved
 Check 'they are saved to the profile at once with the permission names' ($s.Count -eq 3 -and ($s -contains "blocked`tcamera`thttps://example.com") -and ($s -contains "blocked`tlocation`thttps://example.com") -and ($s -contains "blocked`tmicrophone`thttps://news.test")) ($s -join ' | ')
 SetSite $d 'http://insecure.example';Click $d 607
 Check 'an insecure or invalid site is refused and nothing is added' ((ListItems $d).Count -eq 3 -and (Status $d) -like 'Enter a secure website*' -and (Saved).Count -eq 3) (Status $d)
 Check 'blocking the same site and permission twice does not duplicate it' ($(SetSite $d 'example.com';Choose $d 0;Click $d 607;(ListItems $d).Count -eq 3 -and (Saved).Count -eq 3)) 'still 3'
 # Remove one
 Select-Rows $d @(1)
 Check 'Remove selected is enabled once a row is chosen' ([PmDlg]::IsWindowEnabled((Item $d 608))) 'enabled'
 Click $d 608
 $items=ListItems $d
 Check 'removing a selected block drops only it, in the list and in the saved file' ($items.Count -eq 2 -and -not ($items -like '*location*') -and (Saved).Count -eq 2 -and -not ((Saved) -contains "blocked`tlocation`thttps://example.com")) ($items -join ' | ')
 # Done keeps everything; reopen shows it
 Click $d 1
 Check 'Done closes the dialog' (Gone) 'closed'
 Cmd 'permission-manager';$d=Wait-Dlg
 Check 'reopening shows the same saved blocks' ((ListItems $d).Count -eq 2) ((ListItems $d) -join ' | ')
 Click $d 1;[void](Gone)
 # Restart: the profile keeps them
 Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force}
 Launch
 Cmd 'permission-manager';$d=Wait-Dlg
 Check 'after a full restart the blocks are still there' ((ListItems $d).Count -eq 2 -and (ListItems $d)[0] -like '*camera') ((ListItems $d) -join ' | ')
 # Remove all asks first. Post the button command so the test can drive the resulting modal prompt.
 [void][PmDlg]::PostMessageW($d,0x0111,[IntPtr]609,(Item $d 609))
 $box=Wait-Dlg 8 'Raijin'
 $body=if($box -ne [IntPtr]::Zero){$label=Item $box 101;if($label -eq [IntPtr]::Zero){$label=Item $box 0xFFFF};[PmDlg]::Text($label)}
 Check 'Remove all asks before it removes anything' ($body -like 'Remove all 2 saved permission blocks?*' -and (Saved).Count -eq 2) $body
 Click $box 7   # No
 Check 'answering No keeps every block' ((ListItems $d).Count -eq 2 -and (Saved).Count -eq 2) ((Saved) -join ' | ')
 [void][PmDlg]::PostMessageW($d,0x0111,[IntPtr]609,(Item $d 609))
 $box=Wait-Dlg 8 'Raijin'
 Click $box 6   # Yes
 Check 'answering Yes removes them all from the list and the profile' ((ListItems $d).Count -eq 0 -and (Saved).Count -eq 0 -and (Status $d) -like '*No saved blocks.*') ((Status $d))
 Click $d 1;[void](Gone)
}catch{$failure=$_.Exception.Message;throw}finally{
 if($p -and !$p.HasExited){Stop-NativeFixture $p $data;[void]$p.WaitForExit(12000);if(!$p.HasExited){Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue}}
 @{schema=1;nativeSha256=(Get-FileHash $NativeExe).Hash;failure=$failure;checks=$checks.ToArray();scope='Owned disposable profile; the manager dialog controls only; no page or network.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
$checks|ForEach-Object{[pscustomobject]$_}|Format-Table name,success,value -AutoSize
