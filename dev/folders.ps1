# How a folder that another program shows opens: by Windows' call, by explorer /select, and plainly. Real terminal.
Add-Type @'
using System;using System.Text;using System.Threading;using System.Collections.Generic;using System.Diagnostics;using System.Runtime.InteropServices;
public static class S2{
 [DllImport("shell32.dll",CharSet=CharSet.Unicode)]static extern int SHParseDisplayName(string n,IntPtr b,out IntPtr p,uint i,out uint o);
 [DllImport("shell32.dll")]static extern int SHOpenFolderAndSelectItems(IntPtr f,uint c,IntPtr a,uint fl);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 static HashSet<IntPtr> All(string c){var s=new HashSet<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,c,null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 public static string Run(string f,string how){
  var e0=All("CabinetWClass");var m0=All("meniscus.Files");var t=Stopwatch.StartNew();int r=1;long took=-1;var log=new StringBuilder();
  var th=new Thread(()=>{ if(how=="api"){CoInitializeEx(IntPtr.Zero,2);IntPtr p;uint o;SHParseDisplayName(f,IntPtr.Zero,out p,0,out o);r=SHOpenFolderAndSelectItems(p,0,IntPtr.Zero,0);}else{Process.Start("explorer.exe",how=="select"?"/select,\""+f+"\"":"\""+f+"\"");r=0;} took=t.ElapsedMilliseconds;});
  th.SetApartmentState(ApartmentState.STA);th.IsBackground=true;th.Start();var seen=new HashSet<IntPtr>();var mine=new HashSet<IntPtr>();
  long quiet=0;while(t.ElapsedMilliseconds<26000){
   foreach(var k in new[]{"CabinetWClass","meniscus.Files"})foreach(var h in All(k))if(!(k[0]=='C'?e0:m0).Contains(h)&&seen.Add(h)){log.Append(" "+k+" after "+t.ElapsedMilliseconds+" ms;");quiet=t.ElapsedMilliseconds;}
   if(took>=0&&t.ElapsedMilliseconds-Math.Max(took,quiet)>3000)break;Thread.Sleep(15);}
  log.Append(" theirs left: "+(All("CabinetWClass").Count-e0.Count)+";");log.Append(" front is new: "+seen.Contains(GetForegroundWindow()));
  foreach(var h in seen)PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);
  return how+": 0x"+r.ToString("x")+" in "+took+" ms;"+log;}
 [DllImport("ole32.dll")]static extern int CoInitializeEx(IntPtr a,uint b);
}
'@
$t="$PSScriptRoot\..\target\dev"; $o="$t\folders.txt"; $at="$((Get-Item $t).FullName)\show me"; Set-Content $o $null
$null=New-Item -ItemType Directory -Force $at; 1..60|%{Set-Content ("$at\file {0:00}.txt" -f $_) $_}
[S2]::Run("$at\file 45.txt",'api')|Add-Content $o; Start-Sleep 1
[S2]::Run("$at\file 07.txt",'select')|Add-Content $o; Start-Sleep 1
[S2]::Run("$at",'folder')|Add-Content $o
Add-Content $o 'done'
