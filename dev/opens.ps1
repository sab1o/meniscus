# Every picture of a Files window as it opens, with 14 px round it: target/dev/opens-near-*.png and opens-nobody-*.png,
# only those that differ, named by the milliseconds. Closes only what it opened. Real terminal.
param([string]$Out="$PSScriptRoot\..\target\dev",[string]$At="$env:WINDIR")
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;
public static class Op{
 [StructLayout(LayoutKind.Sequential)]struct R{public int l,t,r,b;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetProp(IntPtr h,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("winmm.dll")]static extern uint timeBeginPeriod(uint ms);
 static List<IntPtr> All(bool seen){var s=new List<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(IsWindowVisible(a)==seen)s.Add(a);return s;}
 public static void Near(){foreach(var h in All(false))if(GetProp(h,"meniscus.ready")!=IntPtr.Zero)PostMessage(h,0x8000+70,IntPtr.Zero,IntPtr.Zero);}
 public static string Run(string exe,string at,string to){SetProcessDPIAware();timeBeginPeriod(1);var had=All(true);var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,"--files \""+at+"\""){UseShellExecute=false});
  IntPtr w=IntPtr.Zero;while(w==IntPtr.Zero&&t.ElapsedMilliseconds<8000)foreach(var h in All(true))if(!had.Contains(h))w=h;
  R r;GetWindowRect(w,out r);var size=new Size(r.r-r.l+28,r.b-r.t+28);var all=new List<Bitmap>();var when=new List<double>();double from=t.Elapsed.TotalMilliseconds;
  while(t.Elapsed.TotalMilliseconds-from<900&&all.Count<90){var b=new Bitmap(size.Width,size.Height,PixelFormat.Format32bppRgb);using(var g=Graphics.FromImage(b))g.CopyFromScreen(r.l-14,r.t-14,0,0,size);all.Add(b);when.Add(t.Elapsed.TotalMilliseconds);}
  PostMessage(w,0x10,IntPtr.Zero,IntPtr.Zero);long last=0;int n=0;
  for(int i=0;i<all.Count;i++){var b=all[i];var d=b.LockBits(new Rectangle(0,0,b.Width,b.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var row=new int[b.Width];long s=17;for(int y=0;y<b.Height;y++){Marshal.Copy(new IntPtr(d.Scan0.ToInt64()+(long)y*d.Stride),row,0,row.Length);foreach(var v in row)s=s*31+v;}b.UnlockBits(d);
   if(s!=last){b.Save(to+"-"+when[i].ToString("0000")+".png");n++;}last=s;b.Dispose();}
  return n+" of "+all.Count;}
}
'@
Remove-Item "$Out\opens-*.png" -EA 0; $o=@()
foreach($i in 'nobody','near'){ if($i -eq 'near'){[Op]::Near(); Start-Sleep -m 1200}; $o+="$i "+[Op]::Run("$env:USERPROFILE\Meniscus\Meniscus.exe",$At,"$((Resolve-Path $Out).Path)\opens-$i"); Start-Sleep 4 }
$o+='alldone'; $o|Out-File "$Out\opens.txt" -Encoding utf8
