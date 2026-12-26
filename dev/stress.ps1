# Opens everything the dock has, one after the other, and tells the most memory each held and what is left after it;
# then many times over quickly, and looks for what stays behind. Nothing it opens is photographed or read.
#   & .\dev\stress.ps1 [-Name before] [-Rounds 25]
param([string]$Name='', [int]$Rounds=25)
$t="$PSScriptRoot\..\target\dev"; $out="$t\stress$Name.txt"; Remove-Item $out -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"; Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;using System.Threading;using System.Diagnostics;using System.Runtime.InteropServices;
public static class Lk{
 [StructLayout(LayoutKind.Sequential)]public struct M{public uint cb,faults;public UIntPtr peakws,ws,qpp,qp,qpn,qn,pagefile,peakpf,priv,own;public ulong shared;}
 [DllImport("psapi.dll")]static extern bool GetProcessMemoryInfo(IntPtr h,ref M m,uint n);
 public static M Of(IntPtr h){var m=new M();m.cb=(uint)Marshal.SizeOf(typeof(M));GetProcessMemoryInfo(h,ref m,m.cb);return m;}
 static volatile bool on;static Thread th;static double most,commit;
 public static void Begin(IntPtr h){on=true;most=commit=0;th=new Thread(()=>{while(on){var m=Of(h);most=Math.Max(most,(double)m.own/1048576);commit=Math.Max(commit,(double)m.priv/1048576);Thread.Sleep(4);}});th.Start();}
 public static double[] End(){on=false;th.Join();return new[]{most,commit};}
 public static double Own(IntPtr h){return (double)Of(h).own/1048576;}public static double Priv(IntPtr h){return (double)Of(h).priv/1048576;}
}
'@
function Say($s){ $s | Out-File $out -Append -Encoding ascii }
$until=(Get-Date).AddMinutes(9); while(!(Alone)){ if((Get-Date) -gt $until){ Say 'in use'; Say 'alldone'; return }; Start-Sleep 1 }
$dock=[S]::All('meniscus.Dock')[0]; $id=0; [void][S]::GetWindowThreadProcessId($dock,[ref]$id); $p=Get-Process -Id $id; $h=$p.Handle
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $y=$s.Bottom-36
function State($what){ $p.Refresh(); Say ("{0,-26} own {1,5:n1} MB  commit {2,6:n1}  handles {3}  threads {4}  cpu {5:n0} ms" -f $what,[Lk]::Own($h),[Lk]::Priv($h),$p.HandleCount,$p.Threads.Count,$p.TotalProcessorTime.TotalMilliseconds) }
function Esc { if(Alone){ Tap 0x1B 15; Mark } }
$steps=[ordered]@{
 'start'={ Tap 0x5B 20 }
 'start, typing'={ Tap 0x5B 20; Start-Sleep -m 300; foreach($c in 0x53,0x45,0x54,0x54,0x49){ Tap $c 15; Start-Sleep -m 60 } }
 'clock panel'={ Click ($s.Right-60) $y }
 'desktop menu'={ Click ($s.Left+960) ($s.Top+500) -Right }
 'start button menu'={ Chord 0x5B 0x58 }
 'control center'={ Chord 0x5B 0x41 }
 'clipboard'={ Chord 0x5B 0x56 }
 'run'={ Chord 0x5B 0x52 }
 'dock hover'={ foreach($x in 700,760,820,880,940,1000,1060,1120){ PointAt ($s.Left+$x) $y; Start-Sleep -m 120 } }
 'alt tab'={ KD 0x12; Tap 0x09 15; Start-Sleep -m 500; Tap 0x1B 15; KU 0x12 }
}
State 'before'
foreach($k in $steps.Keys){ if(!(Alone)){ Say 'stopped: in use'; break }
  $a=[Lk]::Own($h); [Lk]::Begin($h); & $steps[$k]; Mark; Start-Sleep -m 700; Esc; Start-Sleep -m 500; $m=[Lk]::End()
  Say ("  {0,-24} {1,5:n1} before, {2,5:n1} at most, {3,5:n1} after; commit at most {4,6:n1}" -f $k,$a,$m[0],[Lk]::Own($h),$m[1]) }
if(Alone){ PointAt ($s.Left+960) ($s.Top+400); Mark }
State 'after one of each'; Start-Sleep 19; State 'after 19 s of rest'
foreach($half in 1,2){ [Lk]::Begin($h); $n=0
  foreach($i in 1..$Rounds){ if(!(Alone)){break}; & $steps[($i % 6)]; Mark; Start-Sleep -m 60; Esc; Start-Sleep -m 30; $n++ }
  $m=[Lk]::End(); State "$n quick ones, half $half"; Say ("  at most {0:n1}, commit {1:n1}" -f $m[0],$m[1]) }
if(Alone){ PointAt ($s.Left+960) ($s.Top+400); Mark }
Start-Sleep 19; State 'after 19 s of rest'; Say 'alldone'
