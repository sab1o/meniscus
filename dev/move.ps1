# What moving the mouse costs: over the dock, over an open menu of the desktop, and over the bare
# desktop. Moves are sent to the second screen's windows 250 times a second; needs install -Times.
param([int]$Seconds=4,[string[]]$Where=@('dock','menu','desk'))
Add-Type @'
using System;using System.Text;using System.Threading;using System.Runtime.InteropServices;
public static class Mv{delegate bool P(IntPtr h,IntPtr l);public struct R{public int l,t,r,b;}
[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("winmm.dll")]static extern uint timeBeginPeriod(uint p);
public static IntPtr Find(string c){IntPtr o=IntPtr.Zero;EnumWindows((h,l)=>{var s=new StringBuilder(99);GetClassName(h,s,99);R r;GetWindowRect(h,out r);if(s.ToString()==c&&r.l<0)o=h;return true;},IntPtr.Zero);return o;}
public static IntPtr At(int x,int y){return (IntPtr)((y<<16)|x);}
public static void Go(IntPtr h,int x0,int y0,int w,int t,double s){timeBeginPeriod(1);var c=System.Diagnostics.Stopwatch.StartNew();while(c.Elapsed.TotalSeconds<s){double a=c.Elapsed.TotalSeconds*2.2;PostMessage(h,0x200,IntPtr.Zero,At(x0+(int)(w*(0.5+0.5*Math.Sin(a))),y0+(int)(t*(0.5+0.5*Math.Cos(a*1.7)))));Thread.Sleep(4);}}}
'@
$dock=[Mv]::Find('meniscus.Dock');$desk=[Mv]::Find('meniscus.Desktop');$id=0;[void][Mv]::GetWindowThreadProcessId($desk,[ref]$id);$p=Get-Process -Id $id
$f="$PSScriptRoot\..\target\dev\times.txt"
foreach($w in $Where){
  if($w -eq 'menu'){ $l=[Mv]::At(700,250);[void][Mv]::PostMessage($desk,0x205,[IntPtr]0,$l);Start-Sleep -m 900 }
  $n=if(Test-Path $f){(Get-Content $f).Count}else{0};$p.Refresh();$c=$p.TotalProcessorTime.TotalMilliseconds
  switch($w){ 'dock'{[Mv]::Go($dock,820,1030,320,20,$Seconds)} 'menu'{[Mv]::Go($dock,720,270,200,300,$Seconds)} 'desk'{[Mv]::Go($desk,300,200,1200,500,$Seconds)} }
  $p.Refresh();$d=($p.TotalProcessorTime.TotalMilliseconds-$c)/$Seconds; $k=if(Test-Path $f){(Get-Content $f).Count-$n}else{0}
  "{0}: {1:n0} ms cpu a second = {2:n1} %, {3:n0} frames a second" -f $w,$d,($d/10/[Environment]::ProcessorCount),($k/$Seconds)
  if($w -eq 'menu'){ $l=[Mv]::At(1500,850);[void][Mv]::PostMessage($dock,0x201,[IntPtr]1,$l);[void][Mv]::PostMessage($dock,0x202,[IntPtr]0,$l);[void][Mv]::PostMessage($desk,0x201,[IntPtr]1,$l);[void][Mv]::PostMessage($desk,0x202,[IntPtr]0,$l);Start-Sleep -m 600 }else{[void][Mv]::PostMessage($(if($w -eq 'dock'){$dock}else{$desk}),0x2A3,[IntPtr]0,[IntPtr]0);Start-Sleep -m 400}
}
