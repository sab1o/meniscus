# The process of Instant Replay by itself, with settings of its own in target/dev: how soon it is there, what it holds and
# uses while the screen is as it is, a film asked for as the keys do, and whether it ends once it is switched off. The film
# is measured by its size alone and deleted. Writes nothing of the user's.
param([int]$Seconds=20)
$t=(Resolve-Path "$PSScriptRoot\..\target\dev").Path; $data="$t\replaydata"; New-Item -ItemType Directory -Force "$data\Meniscus" | Out-Null
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Rp{[StructLayout(LayoutKind.Sequential)]public struct C{public IntPtr k;public int n;public IntPtr p;}
[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowW(string c,string t);
[DllImport("user32.dll")]static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr w,ref C l,uint f,uint ms,out IntPtr r);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern uint RegisterWindowMessageW(string s);[DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
public static long Ask(string path){var c=new C{k=(IntPtr)7,n=path.Length*2,p=Marshal.StringToHGlobalUni(path)};IntPtr r;SendMessageTimeoutW(FindWindowW("meniscus.Replay",null),0x4A,IntPtr.Zero,ref c,2,20000,out r);Marshal.FreeHGlobal(c.p);return (long)r;}}
'@
if([Rp]::FindWindowW('meniscus.Replay',$null) -ne [IntPtr]::Zero){ 'one runs already: not touched'; return }
$file="$data\Meniscus\meniscus.json"; '{"replay":true,"replay_seconds":15}' | Set-Content $file -Encoding ascii
$was=$env:LOCALAPPDATA; $env:LOCALAPPDATA=$data; $w=[Diagnostics.Stopwatch]::StartNew()
$p=Start-Process "$PSScriptRoot\..\target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe" '--replay' -PassThru; $env:LOCALAPPDATA=$was
while([Rp]::FindWindowW('meniscus.Replay',$null) -eq [IntPtr]::Zero -and $w.ElapsedMilliseconds -lt 5000 -and !$p.HasExited){ Start-Sleep -m 5 }
"there after $($w.ElapsedMilliseconds) ms"; Start-Sleep 3; $p.Refresh(); $a=$p.TotalProcessorTime.TotalMilliseconds; $w.Restart(); Start-Sleep $Seconds; $p.Refresh()
"processor $([math]::Round(($p.TotalProcessorTime.TotalMilliseconds-$a)/$w.ElapsedMilliseconds*100/[Environment]::ProcessorCount,2)) %"
$own=(Get-Counter "\Process($($p.ProcessName)*)\ID Process","\Process($($p.ProcessName)*)\Working Set - Private" -EA 0).CounterSamples; $n=($own|?{$_.Path -like '*id process' -and $_.CookedValue -eq $p.Id}).InstanceName
"working set $([math]::Round($p.WorkingSet64/1MB)) MB, private $([math]::Round($p.PrivateMemorySize64/1MB)) MB, threads $($p.Threads.Count)"
$to="$data\test.mp4"; foreach($i in 1..2){ $w.Restart(); $r=[Rp]::Ask($to); "saved $($r/10) s in $($w.ElapsedMilliseconds) ms, $([math]::Round((Get-Item $to -EA 0).Length/1MB,1)) MB"; Remove-Item $to -EA 0; Start-Sleep 1 }
'{"replay":false}' | Set-Content $file -Encoding ascii
[void][Rp]::PostMessageW([Rp]::FindWindowW('meniscus.Replay',$null),[Rp]::RegisterWindowMessageW('meniscus.changed'),[IntPtr]::Zero,[IntPtr]::Zero); $w.Restart()
if($p.WaitForExit(5000)){ "switched off: gone after $($w.ElapsedMilliseconds) ms, code $($p.ExitCode)" }else{ 'STILL THERE'; Stop-Process $p.Id }
