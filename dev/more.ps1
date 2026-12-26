# What "Show more options" of the desktop costs, on the second screen: processor time per thread.
param([int]$Times=3)
cd $PSScriptRoot\..; . dev\seen.ps1
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Tn{[DllImport("kernel32.dll")]static extern IntPtr OpenThread(uint a,bool i,uint t);[DllImport("kernel32.dll")]static extern int GetThreadDescription(IntPtr h,out IntPtr d);[DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
public static string Name(int t){IntPtr h=OpenThread(0x800,false,(uint)t),d;if(h==IntPtr.Zero)return "?";GetThreadDescription(h,out d);CloseHandle(h);return Marshal.PtrToStringUni(d);}}
'@
function Left($c){[S]::All($c)|?{$r=New-Object S+R;[void][S]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1}
function Go($h,$m,$x,$y,$w=0){[void][S]::PostMessage($h,$m,[IntPtr]$w,[IntPtr](($y -shl 16) -bor $x))}
$desk=Left 'meniscus.Desktop';$dock=Left 'meniscus.Dock';$id=0;[void][S]::GetWindowThreadProcessId($dock,[ref]$id);$p=Get-Process -Id $id
function T{$p.Refresh();$m=@{};foreach($t in $p.Threads){try{$m[$t.Id]=$t.TotalProcessorTime.TotalMilliseconds}catch{}};$m}
function Say($what,$a,$b){ $d=@(foreach($k in $b.Keys){$v=$b[$k]-$(if($a.ContainsKey($k)){$a[$k]}else{0});if($v -gt 1){[pscustomobject]@{k=$k;v=$v}}})|sort v -Desc
  "{0}: {1:n0} ms   {2}" -f $what,($d|measure v -Sum).Sum,(($d|select -First 6|%{"$([Tn]::Name($_.k))[$($_.k)] $([int]$_.v)"}) -join ', ') }
for($i=0;$i -lt $Times;$i++){
  $a=T; Go $desk 0x205 700 250; Start-Sleep -m 900; $b=T; Say 'menu' $a $b
  Go $dock 0x200 800 728; Start-Sleep -m 60; Go $dock 0x201 800 728 1; Start-Sleep -m 40; Go $dock 0x202 800 728; Start-Sleep -m 1200; $c=T; Say 'more' $b $c
  if($i -eq 0){Shot 'more' -1400 100 900 980}
  Go $dock 0x201 1700 200 1; Go $dock 0x202 1700 200; Start-Sleep -m 900; Say 'shut' $c (T) }
