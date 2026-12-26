# Where one thread of a program is now, by the names Windows exports: for a thread that never comes back.
#   & .\dev\stack.ps1 -Id <process> -Thread <thread>
# Only that thread is held, for a moment.
param([int]$Id,[int]$Thread)
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Diagnostics;using System.Runtime.InteropServices;
public static class Walk{
 [DllImport("kernel32")]static extern IntPtr OpenProcess(uint a,bool i,int p);[DllImport("kernel32")]static extern IntPtr OpenThread(uint a,bool i,int t);
 [DllImport("kernel32")]static extern int SuspendThread(IntPtr t);[DllImport("kernel32")]static extern int ResumeThread(IntPtr t);
 [DllImport("kernel32")]static extern bool GetThreadContext(IntPtr t,IntPtr c);
 [DllImport("dbghelp",CharSet=CharSet.Unicode)]static extern bool SymInitializeW(IntPtr p,string s,bool all);[DllImport("dbghelp")]static extern uint SymSetOptions(uint o);
 [DllImport("dbghelp")]static extern bool SymFromAddr(IntPtr p,ulong a,out ulong d,IntPtr s);
 [DllImport("dbghelp")]static extern IntPtr SymFunctionTableAccess64(IntPtr p,ulong a);[DllImport("dbghelp")]static extern ulong SymGetModuleBase64(IntPtr p,ulong a);
 delegate IntPtr F(IntPtr p,ulong a);delegate ulong M(IntPtr p,ulong a);
 [DllImport("dbghelp")]static extern bool StackWalk64(uint m,IntPtr p,IntPtr t,IntPtr f,IntPtr c,IntPtr r,F a,M b,IntPtr x);
 public static void Go(int pid,int tid){
  var p=OpenProcess(0x1F0FFF,false,pid);var t=OpenThread(0x1FFFFF,false,tid);SymSetOptions(0x2|0x4);SymInitializeW(p,"",true);
  var raw=Marshal.AllocHGlobal(1264);var c=new IntPtr((raw.ToInt64()+15)&~15L);for(int i=0;i<1232;i++)Marshal.WriteByte(c,i,0);
  Marshal.WriteInt32(c,0x30,0x10001F);SuspendThread(t);
  try{ GetThreadContext(t,c);var f=Marshal.AllocHGlobal(512);for(int i=0;i<512;i++)Marshal.WriteByte(f,i,0);
   Action<int,int> set=(o,r)=>{Marshal.WriteInt64(f,o,Marshal.ReadInt64(c,r));Marshal.WriteInt32(f,o+12,3);};
   set(0,0xF8);set(32,0xA0);set(48,0x98);
   var s=Marshal.AllocHGlobal(1024);F a=SymFunctionTableAccess64;M b=SymGetModuleBase64;var mods=Process.GetProcessById(pid).Modules;
   for(int n=0;n<60&&StackWalk64(0x8664,p,t,f,c,IntPtr.Zero,a,b,IntPtr.Zero);n++){ ulong at=(ulong)Marshal.ReadInt64(f,0);if(at==0)break;
    for(int i=0;i<88;i++)Marshal.WriteByte(s,i,0);Marshal.WriteInt32(s,0,88);Marshal.WriteInt32(s,80,900);ulong d;string name="?";
    if(SymFromAddr(p,at,out d,s))name=Marshal.PtrToStringAnsi(new IntPtr(s.ToInt64()+84))+"+0x"+d.ToString("x");
    string mod="?";ulong off=0;foreach(ProcessModule m in mods){ulong q=(ulong)m.BaseAddress.ToInt64();if(at>=q&&at<q+(ulong)m.ModuleMemorySize){mod=m.ModuleName;off=at-q;}}
    Console.WriteLine("{0,2} {1}+0x{2:x}  {3}",n,mod,off,name);}
  }finally{ResumeThread(t);} }
}
'@
[Walk]::Go($Id,$Thread)
