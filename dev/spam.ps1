# What right-clicking the desktop over and over costs, by thread. Sent as messages to the desktop of
# the second screen: the user's mouse stays theirs.
param([int]$Seconds=5,[int]$Gap=180)
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;using System.Collections.Generic;
public static class Sp{delegate bool P(IntPtr h,IntPtr l);[StructLayout(LayoutKind.Sequential)]public struct R{public int l,t,r,b;}
[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
[DllImport("kernel32.dll")]static extern IntPtr OpenThread(uint a,bool i,uint t);[DllImport("kernel32.dll")]static extern int GetThreadDescription(IntPtr h,out IntPtr d);[DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
public static string Name(int t){IntPtr h=OpenThread(0x800,false,(uint)t),d;if(h==IntPtr.Zero)return "?";GetThreadDescription(h,out d);string s=Marshal.PtrToStringUni(d);CloseHandle(h);return s;}
public static IntPtr Desk(){IntPtr o=IntPtr.Zero;EnumWindows((h,l)=>{var s=new StringBuilder(99);GetClassName(h,s,99);R r;GetWindowRect(h,out r);if(s.ToString()=="meniscus.Desktop"&&r.l!=0)o=h;return true;},IntPtr.Zero);return o;}}
'@
$h=[Sp]::Desk(); if($h -eq [IntPtr]::Zero){'no second desktop';return}
$id=0; $ui=[Sp]::GetWindowThreadProcessId($h,[ref]$id); $p=Get-Process -Id $id
function T{$p.Refresh();$m=@{};foreach($t in $p.Threads){try{$m[$t.Id]=$t.TotalProcessorTime.TotalMilliseconds}catch{}};$m}
$a=T; $c=$p.TotalProcessorTime.TotalMilliseconds; $w=[Diagnostics.Stopwatch]::StartNew(); $n=0
while($w.Elapsed.TotalSeconds -lt $Seconds){ $x=500+(($n*137)%900);$y=250+(($n*71)%400);$l=[IntPtr](($y -shl 16) -bor $x); [void][Sp]::PostMessage($h,0x200,[IntPtr]0,$l);[void][Sp]::PostMessage($h,0x204,[IntPtr]2,$l);[void][Sp]::PostMessage($h,0x205,[IntPtr]0,$l);$n++;Start-Sleep -m $Gap }
$s=$w.Elapsed.TotalSeconds; $b=T; "{0} clicks, {1:n0} ms cpu a second = {2:n1} % of this PC ({3} threads)" -f $n,(($p.TotalProcessorTime.TotalMilliseconds-$c)/$s),((($p.TotalProcessorTime.TotalMilliseconds-$c)/$s)/10/[Environment]::ProcessorCount),[Environment]::ProcessorCount
$b.GetEnumerator() | % { $d=$_.Value-$(if($a.ContainsKey($_.Key)){$a[$_.Key]}else{0}); if($d -gt 20){ [pscustomobject]@{ms=[int]($d/$s);id=$_.Key;name=$(if($_.Key -eq $ui){'UI'}else{[Sp]::Name($_.Key)})} } } | sort ms -Desc | ft -a
[void][Sp]::PostMessage($h,0x201,[IntPtr]1,[IntPtr]((900 -shl 16) -bor 1000));[void][Sp]::PostMessage($h,0x202,[IntPtr]0,[IntPtr]((900 -shl 16) -bor 1000))
