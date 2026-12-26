# How evenly a Files window glides in: how many steps its fade has, seen from outside, and the longest it stood
# still on the way. Opens and closes only its own, once nobody has touched the PC for a minute. Real terminal.
param([string]$Exe="$env:USERPROFILE\Meniscus\Meniscus.exe",[string]$At="$env:WINDIR\System32",[int]$Times=6,[string]$Out="$PSScriptRoot\..\target\dev\glide.txt")
. "$PSScriptRoot\mine.ps1"
Add-Type @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;
public static class Gl{
 [StructLayout(LayoutKind.Sequential)]public struct R{public int l,t,r,b;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]static extern bool GetLayeredWindowAttributes(IntPtr h,out uint k,out byte a,out uint f);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 static List<IntPtr> All(){var s=new List<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 public static IntPtr Last;
 public static string Run(string exe,string at){var had=All();var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,"--files \""+at+"\""){UseShellExecute=false});IntPtr w=IntPtr.Zero;while(w==IntPtr.Zero&&t.ElapsedMilliseconds<8000)foreach(var h in All())if(!had.Contains(h))w=h;Last=w;
  double from=t.Elapsed.TotalMilliseconds,last=from,most=0,over=0;int steps=0,seen=-1;while(t.Elapsed.TotalMilliseconds-from<400){uint k,f;byte a;double n=t.Elapsed.TotalMilliseconds;int s=GetLayeredWindowAttributes(w,out k,out a,out f)?a:255;if(s!=seen){if(seen>0){most=Math.Max(most,n-last);}if(seen>=0)steps++;last=n;seen=s;over=n;}}
  return "seen after "+from.ToString("0")+" ms, "+steps+" steps of the fade, over "+(over-from).ToString("0")+" ms, longest stop "+most.ToString("0.0")+" ms";}
}
'@
$o=@(); $t=Get-Date; while(-not (Alone)){ if(((Get-Date)-$t).TotalMinutes -gt 9){'somebody is here; alldone'|Out-File $Out -Encoding utf8; exit}; Start-Sleep 3 }
$keep=[IntPtr]::Zero
foreach($how in 'the first window','beside another'){ $o+=$how; foreach($i in 1..$Times){ $o+='  '+[Gl]::Run($Exe,$At); $w=[Gl]::Last; Start-Sleep 1; if($how -eq 'the first window' -and $i -eq $Times){$keep=$w}else{[void][Gl]::PostMessage($w,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}; Start-Sleep 3 } }
[void][Gl]::PostMessage($keep,0x10,[IntPtr]::Zero,[IntPtr]::Zero); $o+='alldone'; $o|Out-File $Out -Encoding utf8
