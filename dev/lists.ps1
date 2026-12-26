# How long a folder of 1,000, 10,000 and 100,000 files takes to stand still in a new Files window, from being asked for:
# the median of three after one to warm up, on the installed Meniscus, whose waiting window is ready. Memory is Task
# Manager's figure. Closes only what it opened. Real terminal; hands off for a minute.
param([string]$Out="$PSScriptRoot\..\target\dev\lists.txt")
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Collections.Generic;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;
public static class Ls{
 [StructLayout(LayoutKind.Sequential)]struct R{public int l,t,r,b;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);
 [DllImport("user32.dll")]static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 static HashSet<IntPtr> All(){var s=new HashSet<IntPtr>();IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(IsWindowVisible(a))s.Add(a);return s;}
 static long Sum(Bitmap b){var d=b.LockBits(new Rectangle(0,0,b.Width,b.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var row=new int[b.Width];long s=17;for(int y=0;y<b.Height;y+=3){Marshal.Copy(new IntPtr(d.Scan0.ToInt64()+(long)y*d.Stride),row,0,row.Length);foreach(var v in row)s=s*31+(v&0xF8F8F8);}b.UnlockBits(d);return s;}
 // Seen, still, and the process of the window.
 public static double[] Run(string exe,string at){SetProcessDPIAware();var had=All();var t=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,"--files \""+at+"\""){UseShellExecute=false});
  IntPtr w=IntPtr.Zero;while(w==IntPtr.Zero&&t.ElapsedMilliseconds<8000){foreach(var h in All())if(!had.Contains(h))w=h;System.Threading.Thread.Sleep(1);}
  double seen=t.Elapsed.TotalMilliseconds,still=seen;R r;GetWindowRect(w,out r);
  // The list alone, without the bar and the places beside it.
  int x=r.l+(r.r-r.l)*2/5,y=r.t+(r.b-r.t)/4,cw=(r.r-r.l)/2,ch=(r.b-r.t)/2;long last=0;
  using(var b=new Bitmap(cw,ch,PixelFormat.Format32bppRgb))using(var g=Graphics.FromImage(b))while(t.Elapsed.TotalMilliseconds-still<1300&&t.ElapsedMilliseconds<9000){double now=t.Elapsed.TotalMilliseconds;g.CopyFromScreen(x,y,0,0,b.Size);long s=Sum(b);if(s!=last){last=s;still=t.Elapsed.TotalMilliseconds;}}
  uint p;GetWindowThreadProcessId(w,out p);var a=new[]{seen,still,(double)p};return a;}
 public static void Close(double p){foreach(var h in All()){uint q;GetWindowThreadProcessId(h,out q);if(q==(uint)p)PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);}}
}
'@
$top=Join-Path $env:TEMP "meniscus-lists-$PID"; $o=@()
foreach($n in 1000,10000,100000){ $at="$top\$n"; $null=[IO.Directory]::CreateDirectory($at); for($i=0;$i -lt $n;$i++){[IO.File]::Create("$at\file $i.txt").Dispose()} }
foreach($n in 1000,10000,100000){ $all=@(); foreach($i in 0..3){ $r=[Ls]::Run("$env:USERPROFILE\Meniscus\Meniscus.exe","$top\$n"); if($i){$all+=,$r}
   if($i -eq 3){$m=(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$([int]$r[2])").WorkingSetPrivate/1MB}; [Ls]::Close($r[2]); Start-Sleep -m 2500 }
  $o+="{0,7} files: on screen {1:0} ms, still {2:0} ms ({3}), {4:0} MB" -f $n,(@($all|%{$_[0]}|sort)[1]),(@($all|%{$_[1]}|sort)[1]),(($all|%{$_[1].ToString('0')}) -join ', '),$m }
[IO.Directory]::Delete($top,$true); $o+='alldone'; $o|Out-File $Out -Encoding utf8
