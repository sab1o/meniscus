# Runs a build as the live dock on a throwaway copy of the settings and measures it from outside.
# It never moves the pointer or types: messages go to our own windows only.
param([string]$Exe,[string]$Out='target\dev\live',[int]$Seconds=4)
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Text;using System.Diagnostics;using System.Collections.Generic;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;
public static class L{
 delegate bool P(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);
 [DllImport("user32.dll")]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint f,uint t,out IntPtr r);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern uint RegisterWindowMessage(string s);
 [DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
 public struct R{public int l,t,r,b;}[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 public static List<IntPtr> Find(int pid,string c){var o=new List<IntPtr>();EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);var s=new StringBuilder(99);GetClassName(h,s,99);if(p==pid&&s.ToString()==c)o.Add(h);return true;},IntPtr.Zero);return o;}
 public static IntPtr At(int x,int y){return (IntPtr)((y<<16)|(x&0xffff));}
 // How long the window's thread takes to answer anything at all.
 public static double Answer(IntPtr h){var w=Stopwatch.StartNew();IntPtr r;SendMessageTimeout(h,0,IntPtr.Zero,IntPtr.Zero,2,5000,out r);return w.Elapsed.TotalMilliseconds;}
 // Pictures of a strip as fast as they come: when it first changed, when it last did.
 public static string Watch(int x,int y,int w,int h,int ms,string save){
  var t=Stopwatch.StartNew();byte[] a=null;double first=-1,last=-1;int n=0,k=0;long prev=-1000;
  while(t.ElapsedMilliseconds<ms){using(var b=new Bitmap(w,h,PixelFormat.Format32bppRgb)){using(var g=Graphics.FromImage(b))g.CopyFromScreen(x,y,0,0,b.Size);double at=t.Elapsed.TotalMilliseconds;
   var d=b.LockBits(new Rectangle(0,0,w,h),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var c=new byte[d.Stride*h];Marshal.Copy(d.Scan0,c,0,c.Length);b.UnlockBits(d);n++;
   int diff=0;if(a!=null)for(int i=0;i<c.Length;i+=16)if(Math.Abs(c[i]-a[i])>10)diff++;
   if(a!=null&&diff>40){if(first<0)first=at;last=at;if(save!=null&&k<12&&t.ElapsedMilliseconds-prev>25){prev=t.ElapsedMilliseconds;b.Save(save+(k++)+".png");}}
   a=c;}}
  return string.Format("first change {0:0} ms, settled {1:0} ms, {2} pictures",first,last,n);}
}
'@
[void][L]::SetProcessDPIAware()
$root=(Resolve-Path .).Path; $home2="$root\$Out"; New-Item -ItemType Directory -Force "$home2\meniscus" | Out-Null
$cfg="$home2\meniscus\meniscus.json"
Copy-Item "$env:LOCALAPPDATA\Meniscus\*.json" "$home2\meniscus\" -Force
$real=$env:LOCALAPPDATA; $env:LOCALAPPDATA=$home2
$p=Start-Process $Exe '--dock' -PassThru; $env:LOCALAPPDATA=$real
try{
 $w=[Diagnostics.Stopwatch]::StartNew(); while($w.ElapsedMilliseconds -lt 12000){ $d=[L]::Find($p.Id,'meniscus.Dock'); if($d.Count -and [L]::IsWindowVisible($d[0])){break}; Start-Sleep -m 20 }
 "shown after $($w.ElapsedMilliseconds) ms"; Start-Sleep 5; $p.Refresh()
 "memory: private $([int]($p.PrivateMemorySize64/1MB)) MB, working $([int]($p.WorkingSet64/1MB)) MB"
 $c=$p.TotalProcessorTime; Start-Sleep $Seconds; $p.Refresh(); "idle cpu: $([int]($p.TotalProcessorTime-$c).TotalMilliseconds) ms in $Seconds s"
 $dock=$d | ? { $r=New-Object L+R; [void][L]::GetWindowRect($_,[ref]$r); $r.l -eq 0 } | select -First 1
 $msg=[L]::RegisterWindowMessage('meniscus.changed')
 foreach($s in @(@('dock_size',2),@('dock_size',0),@('dock_time_apart',$false),@('dock_time_apart',$true))){
  $j=Get-Content $cfg -Raw | ConvertFrom-Json; $j.($s[0])=$s[1]; [IO.File]::WriteAllText($cfg,($j | ConvertTo-Json -Depth 5))
  foreach($h in $d){[void][L]::PostMessage($h,$msg,0,0)}
  "$($s[0]) = $($s[1]): " + [L]::Watch(0,960,1920,120,900,"$home2\$($s[0])-$($s[1])-")
 }
 $all=@([L]::Find($p.Id,'meniscus.Desktop'))+@($d)
 $c=$p.TotalProcessorTime; $m=0; for($i=0;$i -lt 40;$i++){ $x=[L]::Answer($dock); if($x -gt $m){$m=$x}; Start-Sleep -m 50 }; "slowest answer while idle: $([int]$m) ms"
 # What another window coming to the front costs.
 foreach($h in $all){[void][L]::PostMessage($h,0x8002,0,0)}; $m=0; $w.Restart(); while($w.ElapsedMilliseconds -lt 1200){ $x=[L]::Answer($dock); if($x -gt $m){$m=$x}; Start-Sleep -m 5 }; "slowest answer after a window came to the front: $([int]$m) ms"
 $desk=[L]::Find($p.Id,'meniscus.Desktop') | ? { $r=New-Object L+R; [void][L]::GetWindowRect($_,[ref]$r); $r.l -eq 0 } | select -First 1
 $b=[L]::At(900,400); [void][L]::PostMessage($desk,0x204,0,$b); [void][L]::PostMessage($desk,0x205,0,$b); "right-click taken in $([int][L]::Answer($desk)) ms"
 Start-Sleep -m 700; [void][L]::PostMessage($desk,0x100,0x1B,0)
 $f=[L]::Find($p.Id,'meniscus.Float')
 for($i=0;$i -lt 3;$i++){ $w.Restart(); [void][L]::PostMessage($d[-1],0x8028,0,0);[void][L]::PostMessage($d[0],0x8028,0,0); while($w.ElapsedMilliseconds -lt 1500 -and -not ($f | ? {[L]::IsWindowVisible($_)})){}; "alt+tab pane visible after $([int]$w.ElapsedMilliseconds) ms"; Start-Sleep -m 400; [void][L]::PostMessage($d[-1],0x8028,3,0);[void][L]::PostMessage($d[0],0x8028,3,0); Start-Sleep -m 600 }
 $p.Refresh(); "memory at the end: private $([int]($p.PrivateMemorySize64/1MB)) MB"
} finally {
 # Asked to end by itself, so that it gives the taskbar and the work area back.
 foreach($h in [L]::Find($p.Id,'meniscus.Dock')){[void][L]::PostMessage($h,0x10,0,0)}
 if(-not $p.WaitForExit(5000)){"still there"; Stop-Process -Id $p.Id}; "ended"
}
Add-Type -AssemblyName System.Windows.Forms; [Windows.Forms.Screen]::AllScreens | % { "work area $($_.WorkingArea)" }
