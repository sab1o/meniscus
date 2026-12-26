# Windows of files in one process: how many processes, what they take, how fast one more opens, and that nothing stays
# behind. Opens and closes only its own windows, once nobody has touched the PC for a minute. Real terminal.
param([string]$Exe="$PSScriptRoot\..\target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe",[switch]$Apart,[string]$Out="$PSScriptRoot\..\target\dev\many.txt")
. "$PSScriptRoot\mine.ps1"
Add-Type @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;
public static class Mw{
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static List<IntPtr> All(){var s=new List<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 public static uint Of(IntPtr h){uint p;GetWindowThreadProcessId(h,out p);return p;}
 public static double Open(string exe,string args,List<IntPtr> had,out IntPtr w){w=IntPtr.Zero;var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,args){UseShellExecute=false});while(w==IntPtr.Zero&&t.ElapsedMilliseconds<8000)foreach(var h in All())if(!had.Contains(h))w=h;return t.Elapsed.TotalMilliseconds;}
}
'@
$o=@(); $t=Get-Date; while(-not (Alone)){ if(((Get-Date)-$t).TotalMinutes -gt 9){'somebody is here; alldone'|Out-File $Out -Encoding utf8; exit}; Start-Sleep 3 }
$mine=@(); $e=(Resolve-Path $Exe).Path; $places="$env:WINDIR\System32","$env:WINDIR","C:\Program Files","$env:WINDIR\Fonts"
foreach($n in 1..4){ $had=[Mw]::All(); $w=[IntPtr]::Zero; $a="--files `"$($places[$n-1])`""; if($n -eq 1 -or $Apart){$a+=' --since 1'}
 $ms=[Mw]::Open($e,$a,$had,[ref]$w); if($w -eq [IntPtr]::Zero){$o+="window $n did not come"; break}; $mine+=$w; Start-Sleep 5
 $ids=@($mine|%{[Mw]::Of($_)}|select -Unique); $c=0;$ws=0;$v=0; foreach($i in $ids){ $p=Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$i"; $c+=$p.PrivateBytes; $ws+=$p.WorkingSetPrivate; Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid_$($i)_%'"|%{$v+=$_.DedicatedUsage} }
 $o+="{0} windows: {1} processes, commit {2:0.0} MB, private set {3:0.0} MB, card {4:0.0} MB, the last came after {5:0} ms" -f $n,$ids.Count,($c/1MB),($ws/1MB),($v/1MB),$ms }
$ids=@($mine|%{[Mw]::Of($_)}|select -Unique)
foreach($w in $mine){ [void][Mw]::PostMessage($w,0x10,[IntPtr]::Zero,[IntPtr]::Zero); Start-Sleep -m 700; $o+="closed one, processes left: $(@(Get-Process -Id $ids -EA 0).Count), windows left: $(@([Mw]::All()|?{$mine -contains $_}).Count)" }
Start-Sleep 3; $o+="at the end: $(@(Get-Process -Id $ids -EA 0).Count) processes"; $o+='alldone'; $o|Out-File $Out -Encoding utf8
