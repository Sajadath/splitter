param([string]$Exe='target\release\splitter.exe')
$ErrorActionPreference='Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class ShellTest{
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindow(string c,IntPtr n);
 [DllImport("user32.dll")]public static extern bool ShowWindowAsync(IntPtr h,int n);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,int msg,int w,int l);
 [DllImport("user32.dll")]public static extern bool IsIconic(IntPtr h);
}
'@
$env:LOCALAPPDATA=(Resolve-Path target).Path+'\tray-test'
$p=Start-Process $Exe -PassThru
try {
 for($i=0;$i -lt 40;$i++){Start-Sleep -Milliseconds 200;$p.Refresh();if($p.MainWindowHandle){break}}
 $h=$p.MainWindowHandle
 if(!$h){throw "No window"}
 Start-Sleep -Seconds 2
 [ShellTest]::ShowWindowAsync($h,6)|Out-Null
 Start-Sleep -Milliseconds 550
 if([ShellTest]::IsWindowVisible($h)){throw "Minimize did not hide"}
 [ShellTest]::PostMessage($h,32971,1,514)|Out-Null
 Start-Sleep -Milliseconds 550
 if(![ShellTest]::IsWindowVisible($h) -or [ShellTest]::IsIconic($h)){throw "Tray click did not restore"}
 [ShellTest]::ShowWindowAsync($h,6)|Out-Null
 Start-Sleep -Milliseconds 450
 $second=Start-Process $Exe -PassThru
 if(!$second.WaitForExit(4000)){throw "Duplicate instance"}
 Start-Sleep -Milliseconds 350
 if(![ShellTest]::IsWindowVisible($h)){throw "Second launch did not restore"}
 [ShellTest]::PostMessage($h,32971,1,517)|Out-Null
 Start-Sleep -Milliseconds 800
 $popup=[ShellTest]::FindWindow('Splitter.Routing.Quick',[IntPtr]::Zero)
 if(!$popup -or ![ShellTest]::IsWindowVisible($popup)){throw "Missing tray menu $popup"}
 "Minimize, tray callback, second launch, popup passed"
} finally {
 if($h){[ShellTest]::PostMessage($h,16,0,0)|Out-Null}
 if(!$p.WaitForExit(5000)){throw "Shutdown timeout"}
 if($p.ExitCode){throw "Exit code $($p.ExitCode)"}
 "Clean shutdown"
}
