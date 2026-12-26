# Right-clicks the second screen's desktop over and over, by messages: the mouse stays the user's. Counts how much of that
# screen is plain black before and during it, and whether the desktop lives on. Keeps no picture. Writes target/dev/black.txt.
param([int]$Seconds=25)
$o="$PSScriptRoot\..\target\dev\black.txt"; Set-Content $o $null
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Text;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;
public static class Bk{delegate bool P(IntPtr h,IntPtr l);[StructLayout(LayoutKind.Sequential)]public struct R{public int l,t,r,b;}
[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
public static IntPtr Desk(){IntPtr o=IntPtr.Zero;EnumWindows((h,l)=>{var s=new StringBuilder(99);GetClassName(h,s,99);R r;GetWindowRect(h,out r);if(s.ToString()=="meniscus.Desktop"&&r.l!=0)o=h;return true;},IntPtr.Zero);return o;}
public static uint Pid(){uint p;GetWindowThreadProcessId(Desk(),out p);return p;}
public static double Black(Rectangle a){using(var b=new Bitmap(a.Width,a.Height,PixelFormat.Format32bppArgb)){using(var g=Graphics.FromImage(b))g.CopyFromScreen(a.Location,Point.Empty,a.Size,CopyPixelOperation.SourceCopy);var d=b.LockBits(new Rectangle(0,0,a.Width,a.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppArgb);var p=new int[a.Width*a.Height];Marshal.Copy(d.Scan0,p,0,p.Length);b.UnlockBits(d);int n=0;foreach(var v in p){if((v&0xff)<10&&((v>>8)&0xff)<10&&((v>>16)&0xff)<10)n++;}return 100.0*n/p.Length;}}}
'@
$h=[Bk]::Desk(); if($h -eq [IntPtr]::Zero){'no second desktop','alldone'|Set-Content $o;return}
$a=([Windows.Forms.Screen]::AllScreens|?{!$_.Primary}|select -First 1).Bounds; $id=[Bk]::Pid()
function To($m,$w,$x,$y){[void][Bk]::PostMessage($h,$m,[IntPtr]$w,[IntPtr](($y -shl 16) -bor $x))}
$was=[Bk]::Black($a); $w=[Diagnostics.Stopwatch]::StartNew(); $n=0; $all=@()
while($w.Elapsed.TotalSeconds -lt $Seconds){ $x=500+(($n*137)%900);$y=250+(($n*71)%400); To 0x200 0 $x $y; To 0x204 2 $x $y; To 0x205 0 $x $y; $n++; Start-Sleep -m $(60,120,200,350)[$n%4]; $all+=[Bk]::Black($a) }
To 0x201 1 1000 900; To 0x202 0 1000 900; Start-Sleep 2
$s=$all|sort
"$n clicks; plain black on that screen: before {0:n1} %, during median {1:n1} %, most {2:n1} %, after {3:n1} %" -f $was,$s[[int]($s.Count/2)],$s[-1],[Bk]::Black($a) | Add-Content $o
"the desktop is the same process: $([Bk]::Pid() -eq $id)", (Get-Content "$env:LOCALAPPDATA\Meniscus\meniscus.log" -Tail 1), "recording: $([bool](Get-Process obs64 -EA 0))", 'alldone' | Add-Content $o
