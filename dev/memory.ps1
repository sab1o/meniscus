# What a running Meniscus really holds: the private pages in RAM (what a task manager shows), by library, heap and stack.
#   & .\dev\memory.ps1 [-Id <process id>]     without it: the dock. Only reads.
param([int]$Id)
if (-not $Id) { $Id = (Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'" | Where-Object CommandLine -like '*--dock*' | Select-Object -First 1).ProcessId }
Add-Type @'
using System;using System.Text;using System.Linq;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class Mem{
 [StructLayout(LayoutKind.Sequential)]struct I{public IntPtr b,a;public uint ap,part;public IntPtr size;public uint state,protect,type,pad;}
 [StructLayout(LayoutKind.Sequential)]struct W{public IntPtr at;public ulong f;}
 [DllImport("kernel32.dll")]static extern IntPtr OpenProcess(uint a,bool i,int p);[DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
 [DllImport("kernel32.dll")]static extern IntPtr VirtualQueryEx(IntPtr h,IntPtr a,out I i,IntPtr n);
 [DllImport("psapi.dll")]static extern bool QueryWorkingSetEx(IntPtr h,[In,Out]W[] w,int n);
 [DllImport("psapi.dll",CharSet=CharSet.Unicode)]static extern uint GetMappedFileName(IntPtr h,IntPtr a,StringBuilder s,uint n);
 public static string Of(int pid){var h=OpenProcess(0x1010|0x400,false,pid);if(h==IntPtr.Zero)return "no access";var o=new StringBuilder();
  var sum=new Dictionary<string,long[]>();var regions=new List<Tuple<long,long,string>>();long at=0;I i;var stacks=new HashSet<long>();
  while(VirtualQueryEx(h,(IntPtr)at,out i,(IntPtr)Marshal.SizeOf(typeof(I)))!=IntPtr.Zero){long size=(long)i.size;
   if(i.state==0x1000){if((i.protect&0x100)!=0)stacks.Add((long)i.a);int n=(int)(size/4096);long priv=0;
    for(int k=0;k<n;k+=4096){int m=Math.Min(4096,n-k);var w=new W[m];for(int j=0;j<m;j++)w[j].at=(IntPtr)((long)i.b+(long)(k+j)*4096);if(QueryWorkingSetEx(h,w,m*16))foreach(var x in w)if((x.f&1)!=0&&(x.f>>15&1)==0)priv+=4096;}
    string what=i.type==0x20000?((i.protect&0x400)!=0?"mapped by the graphics driver":stacks.Contains((long)i.a)?"stacks":"private pages"):null;
    if(what==null){var s=new StringBuilder(260);GetMappedFileName(h,i.a,s,260);what=(i.type==0x1000000?"library ":"file ")+System.IO.Path.GetFileName(s.ToString());}
    long[] t;if(!sum.TryGetValue(what,out t))sum[what]=t=new long[2];t[0]+=priv;if(i.type==0x20000||(i.protect&0xCC)!=0)t[1]+=size;
    if(i.type==0x20000)regions.Add(Tuple.Create(priv,(long)i.a,what));}
   at=(long)i.b+size;}
  o.AppendLine("in RAM MB  committed MB");foreach(var e in sum.OrderByDescending(e=>e.Value[0]).Take(28))o.AppendLine((e.Value[0]/1048576.0).ToString("0.00").PadLeft(8)+(e.Value[1]/1048576.0).ToString("0.0").PadLeft(10)+"  "+e.Key);
  o.AppendLine("all "+(sum.Sum(e=>e.Value[0])/1048576.0).ToString("0.0"));
  o.AppendLine("largest private allocations:");foreach(var g in regions.GroupBy(r=>r.Item2).Select(g=>Tuple.Create(g.Sum(r=>r.Item1),g.Key,g.First().Item3)).OrderByDescending(g=>g.Item1).Take(16))o.AppendLine((g.Item1/1048576.0).ToString("0.00").PadLeft(8)+"  "+g.Item2.ToString("x")+" "+g.Item3);
  CloseHandle(h);return o.ToString();}}
'@
"process $Id"; [Mem]::Of($Id)
