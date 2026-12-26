# How soon each of our windows is on screen on the installed Meniscus, and what it holds: at most while it opens, once it
# stands, at most while it is scrolled, and at rest. Closes only what it opened. Only when nobody is at the PC.
#   & .\dev\windows.ps1 [-Name x] [-Rounds 3]
param([string]$Name='', [int]$Rounds=3)
$t="$PSScriptRoot\..\target\dev"; $out="$t\windows$Name.txt"; Remove-Item $out -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
function Say($s){ $s | Out-File $out -Append -Encoding ascii }
Add-Type @'
using System;using System.Text;using System.Threading;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;
public static class Wn{
 [StructLayout(LayoutKind.Sequential)]public struct M{public uint cb,faults;public UIntPtr peakws,ws,qpp,qp,qpn,qn,pagefile,peakpf,priv,own;public ulong shared;}
 [DllImport("psapi.dll")]static extern bool GetProcessMemoryInfo(IntPtr h,ref M m,uint n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,int[] r);
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 static double Own(IntPtr h){var m=new M();m.cb=(uint)Marshal.SizeOf(typeof(M));GetProcessMemoryInfo(h,ref m,m.cb);return (double)m.own/1048576;}
 static HashSet<IntPtr> All(string c){var s=new HashSet<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,c,null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 static double Most(IntPtr p,int ms){double m=0;var s=Stopwatch.StartNew();while(s.ElapsedMilliseconds<ms){m=Math.Max(m,Own(p));Thread.Sleep(3);}return m;}
 public static string Run(string exe,string args,string cls){
  var had=All(cls);var s=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,args){UseShellExecute=false});IntPtr h=IntPtr.Zero;
  while(h==IntPtr.Zero&&s.ElapsedMilliseconds<5000){foreach(var w in All(cls))if(!had.Contains(w))h=w;if(h==IntPtr.Zero)Thread.Sleep(1);}
  double ms=s.Elapsed.TotalMilliseconds;if(h==IntPtr.Zero)return "never came";uint id;GetWindowThreadProcessId(h,out id);var p=Process.GetProcessById((int)id);var ph=p.Handle;
  double opens=Most(ph,900);Thread.Sleep(1500);double stands=Own(ph);var r=new int[4];GetWindowRect(h,r);IntPtr at=(IntPtr)((((r[1]+r[3])/2)<<16)|(((r[0]+r[2])/2)&0xffff));
  double scrolls=0;for(int i=0;i<40;i++){PostMessage(h,0x20A,(IntPtr)((i<20?-120:120)<<16),at);scrolls=Math.Max(scrolls,Most(ph,40));}
  Thread.Sleep(3500);double rests=Own(ph);PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);
  return ms.ToString("0").PadLeft(4)+" ms; opening at most "+opens.ToString("0.0")+", stands "+stands.ToString("0.0")+", scrolled at most "+scrolls.ToString("0.0")+", at rest "+rests.ToString("0.0")+" MB";}
}
'@
$until=(Get-Date).AddMinutes(20); while(!(Alone)){ if((Get-Date) -gt $until){ Say 'in use'; Say 'alldone'; return }; Start-Sleep 1 }
$exe="$env:USERPROFILE\Meniscus\Meniscus.exe"
foreach($round in 1..$Rounds){ foreach($w in @(@('--files "C:\Windows\System32"','meniscus.Files'),@('--tasks','meniscus.Tasks'),@('--settings','meniscus.Settings'))){
  if(!(Alone)){ Say 'stopped: in use'; Say 'alldone'; return }
  Say ("{0,-30} {1}" -f $w[0],[Wn]::Run($exe,$w[0],$w[1])); Start-Sleep 4 } }
Say 'alldone'
