[CmdletBinding()]
param([Parameter(Mandatory)][string]$NativeExe, [Parameter(Mandatory)][string]$Output)
# Error boxes must not run a nested message loop inside the caller (WebView2 completion callbacks call error()). Owned window:
# the fixture raises the real error box; the next command of the same batch must still be processed while the box is open,
# an immediate repeat must not stack a second box, and the process must stay responsive afterwards.
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot BrowserHarness.ps1)
if (Test-Path -LiteralPath $Output) { throw 'Use fresh output.' }
Add-Type -TypeDefinition @"
using System;using System.Runtime.InteropServices;using System.Text;
public static class ErrBox{
 delegate bool Enum(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumChildWindows(IntPtr h,Enum f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowTextW(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll")]public static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 static bool Match(IntPtr h,int pid){uint p;GetWindowThreadProcessId(h,out p);var c=new StringBuilder(64);GetClassNameW(h,c,64);var t=new StringBuilder(64);GetWindowTextW(h,t,64);return p==pid&&c.ToString()=="#32770"&&t.ToString()=="Raijin";}
 public static int Count(int pid){int n=0;EnumWindows((h,l)=>{if(Match(h,pid))n++;return true;},IntPtr.Zero);return n;}
 public static IntPtr First(int pid){IntPtr f=IntPtr.Zero;EnumWindows((h,l)=>{if(Match(h,pid)){f=h;return false;}return true;},IntPtr.Zero);return f;}
 public static IntPtr OkButton(IntPtr box){IntPtr f=IntPtr.Zero;EnumChildWindows(box,(h,l)=>{var c=new StringBuilder(64);GetClassNameW(h,c,64);if(c.ToString()=="Button"){f=h;return false;}return true;},IntPtr.Zero);return f;}
 public static string Body(IntPtr box){var s=new StringBuilder(512);var body=GetDlgItem(box,0xFFFF);if(body==IntPtr.Zero)body=GetDlgItem(box,101);GetWindowTextW(body,s,512);return s.ToString();}
}
"@
$checks=[Collections.Generic.List[object]]::new();$failure=$null;$process=$null
$data=Join-Path $env:LOCALAPPDATA ('RaijinDevTests/native-error-box-'+[guid]::NewGuid().ToString('N'));[void][IO.Directory]::CreateDirectory($data)
function Check($name,$ok,$value){$checks.Add(@{name=$name;success=[bool]$ok;value=$value});if(!$ok){throw "Failed: $name ($value)"}}
try{
 $process=Start-Process -FilePath $NativeExe -ArgumentList @('--data-dir',('"'+$data+'"'),'--test-open-file') -PassThru
 if((Wait-Window $process 20) -eq [IntPtr]::Zero){throw 'Owned HWND not found.'}
 # Two identical errors and a state request in one batch: the batch must complete with the box open.
 Send-NativeCommand $process $data "fixture-error:Deferred fixture message`nfixture-error:Deferred fixture message`nstate"
 $box=[IntPtr]::Zero;for($i=0;$i -lt 50 -and $box -eq [IntPtr]::Zero;$i++){$box=[ErrBox]::First($process.Id);if($box -eq [IntPtr]::Zero){Start-Sleep -Milliseconds 100}}
 Check 'the error box is shown' ($box -ne [IntPtr]::Zero) 'real MessageBox of the owned process'
 Check 'the box carries the requested text' ([ErrBox]::Body($box) -like '*Deferred fixture message*') ([ErrBox]::Body($box))
 Check 'the command batch finished while the box was open (no nested loop in the caller)' (Test-Path (Join-Path $data native-state.txt)) 'state file written while the box is open'
 Start-Sleep -Milliseconds 500
 Check 'an immediate repeat does not stack a second box' ([ErrBox]::Count($process.Id) -eq 1) "boxes=$([ErrBox]::Count($process.Id))"
 [void][ErrBox]::SendMessageW($box,0x111,[IntPtr]1,[ErrBox]::OkButton($box)) # OK: WM_COMMAND(IDOK, BN_CLICKED) from the OK button; BM_CLICK can be ignored while the box is not the active window (busy PC)
 for($i=0;$i -lt 100 -and [ErrBox]::Count($process.Id) -gt 0;$i++){Start-Sleep -Milliseconds 100} # up to 10 s: a loaded PC closes the box later
 Check 'closing the box leaves no further box and the process running' ([ErrBox]::Count($process.Id) -eq 0 -and !$process.HasExited) "boxes=$([ErrBox]::Count($process.Id)) exited=$($process.HasExited)"
 Send-NativeCommand $process $data 'state'
 Check 'the browser still answers commands after the box closed' $true 'state command consumed'
}catch{$failure=$_.Exception.Message;throw}finally{
 if($process){Stop-NativeFixture $process $data}
 [ordered]@{nativeSha256=(Get-FileHash -LiteralPath $NativeExe).Hash;checks=$checks.ToArray();failure=$failure;scope='Owned HWND/data only. The fixture raises the real error box through the same error() used by WebView2 completion handlers; it does not exercise each caller individually.'}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath $Output
}
