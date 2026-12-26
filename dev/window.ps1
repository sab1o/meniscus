# How long a Files window on a folder takes from being asked for to being on screen, five times, on the installed
# Meniscus and with its waiting window. Closes only what it opened. Real terminal.
param([string]$Out="$PSScriptRoot\..\target\dev\window.txt",[string]$At="$env:WINDIR")
Add-Type @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;
public static class W1{
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 // Without it a sleep of 1 ms takes up to 15.6, and so much too long is what comes out.
 [DllImport("winmm.dll")]static extern uint timeBeginPeriod(uint ms);
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 static HashSet<IntPtr> All(){var s=new HashSet<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 public static double Run(string exe,string at){timeBeginPeriod(1);var had=All();var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,"--files \""+at+"\""){UseShellExecute=false});
  while(t.ElapsedMilliseconds<5000){foreach(var h in All())if(!had.Contains(h)){var ms=t.Elapsed.TotalMilliseconds;System.Threading.Thread.Sleep(900);PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);return ms;}System.Threading.Thread.Sleep(1);}return -1;}
}
'@
$took=1..5|%{ [W1]::Run("$env:USERPROFILE\Meniscus\Meniscus.exe",$At); Start-Sleep 4 }
$s=$took|sort; "median $($s[2].ToString('0.0')) ms of $(($took|%{$_.ToString('0.0')}) -join ', ')","alldone"|Out-File $Out -Encoding utf8
