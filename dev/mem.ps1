# What the memory of Meniscus is made of: private pages by kind and size, and its modules.
Add-Type @'
using System;using System.Collections.Generic;using System.Linq;using System.Runtime.InteropServices;
public static class Mm{
 [StructLayout(LayoutKind.Sequential)]struct M{public IntPtr b,a;public uint ap,part;public IntPtr size;public uint state,prot,type,pad;}
 [DllImport("kernel32.dll")]static extern IntPtr OpenProcess(uint a,bool i,int p);[DllImport("kernel32.dll")]static extern IntPtr VirtualQueryEx(IntPtr h,IntPtr a,out M m,IntPtr l);[DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
 [StructLayout(LayoutKind.Sequential)]struct W{public IntPtr a;public IntPtr f;}
 [DllImport("psapi.dll")]static extern bool QueryWorkingSetEx(IntPtr h,[In,Out]W[] w,int n);
 public static string Look(int pid){IntPtr h=OpenProcess(0x410,false,pid);long at=0;M m;var rows=new Dictionary<long,long[]>();
  long pc=0,pr=0,ir=0,mr=0,sh=0;
  while(VirtualQueryEx(h,(IntPtr)at,out m,(IntPtr)48)!=IntPtr.Zero){long s=(long)m.size;if(m.state==0x1000){int n=(int)(s/4096);var w=new W[n];for(int i=0;i<n;i++)w[i].a=(IntPtr)((long)m.b+i*4096L);QueryWorkingSetEx(h,w,n*16);long r=w.Count(x=>((long)x.f&1)!=0&&((long)x.f>>15&1)==0)*4096L;
    long all=w.Count(x=>((long)x.f&1)!=0)*4096L;sh+=all-r;
    if(m.type==0x20000){pc+=s;pr+=r;long k=(long)m.a;if(!rows.ContainsKey(k))rows[k]=new long[2];rows[k][0]+=s;rows[k][1]+=r;}else if(m.type==0x1000000)ir+=r;else mr+=r;}
   at=(long)m.b+s;}
  CloseHandle(h);string o=string.Format("private committed {0:n1} MB, resident {1:n1}; of images {2:n1}, mapped {3:n1}, shared {4:n1}\n",pc/1e6,pr/1e6,ir/1e6,mr/1e6,sh/1e6);
  foreach(var g in rows.Values.GroupBy(v=>v[0]>8e6?"over 8 MB":v[0]>2e6?"2-8 MB":v[0]>5e5?"0.5-2 MB":"less").OrderBy(g=>g.Key))o+=string.Format("  {0}: {1} blocks, {2:n1} MB, resident {3:n1}\n",g.Key,g.Count(),g.Sum(v=>v[0])/1e6,g.Sum(v=>v[1])/1e6);
  o+="  largest: "+string.Join(", ",rows.Values.OrderByDescending(v=>v[1]).Take(14).Select(v=>string.Format("{0:n1}/{1:n1}",v[1]/1e6,v[0]/1e6)));return o;}}
'@
Get-Process Meniscus,meniscus -ea 0 | %{ "{0} [{1}] {2}: working set {3:n1} MB, private {4:n1} MB, threads {5}, handles {6}" -f $_.Name,$_.Id,$_.StartTime,($_.WorkingSet64/1e6),($_.PrivateMemorySize64/1e6),$_.Threads.Count,$_.HandleCount; if($_.WorkingSet64 -gt 20e6){[Mm]::Look($_.Id); "  modules {0}, {1:n0} MB" -f $_.Modules.Count,(($_.Modules|measure ModuleMemorySize -Sum).Sum/1e6); "  biggest: "+(($_.Modules|sort ModuleMemorySize -Desc|select -First 14|%{"$($_.ModuleName) $([int]($_.ModuleMemorySize/1e6))"}) -join ', ')} }
