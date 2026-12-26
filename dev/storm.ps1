# Opens and closes everything as fast as the keys go, then looks for hangs and leaks.
param([int]$Rounds=14)
cd $PSScriptRoot\..; . dev\seen.ps1
Add-Type 'using System;using System.Runtime.InteropServices;public static class Hang{[DllImport("user32.dll")]public static extern bool IsHungAppWindow(IntPtr h);[DllImport("user32.dll")]public static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint f,uint t,out IntPtr r);[DllImport("user32.dll")]public static extern int GetGuiResources(IntPtr p,int f);}'
$dock=[S]::All('meniscus.Dock')[0]
$p=Get-Process Meniscus | sort PrivateMemorySize64 | select -Last 1
function Say($t){$p.Refresh();"{0,-10} {1} MB, {2} handles, {3} gdi, {4} user, cpu {5} ms" -f $t,[int]($p.PrivateMemorySize64/1MB),$p.HandleCount,[Hang]::GetGuiResources($p.Handle,0),[Hang]::GetGuiResources($p.Handle,1),[int]$p.TotalProcessorTime.TotalMilliseconds}
$worst=0
function Ping1{$w=[Diagnostics.Stopwatch]::StartNew();$r=[IntPtr]0;[void][Hang]::SendMessageTimeout($dock,0,0,0,0,3000,[ref]$r);$t=$w.Elapsed.TotalMilliseconds;if($t -gt $script:worst){$script:worst=$t}}
Say 'before'
foreach($half in 1,2){
  for($i=0;$i -lt $Rounds;$i++){
    Tap 0x5B 8; Ping1; Tap 0x4E 8; Tap 0x4F 8; Ping1; Tap 0x1B 8
    Chord 0x5B 0x41; Ping1; Chord 0x5B 0x56; Ping1; Chord 0x5B 0x58; Ping1; Tap 0x1B 8; Ping1
    KD 0x12; Tap 0x09 8; Tap 0x09 8; Ping1; Tap 0x1B 8; KU 0x12
    foreach($x in 830,900,980,1060,1715,1865){PointAt $x 1044; Start-Sleep -m 12}; Ping1
    Click 1865 1044; Ping1; Click 1715 1044; Ping1; Click 1000 500 -Right; Ping1; Tap 0x1B 8; Tap 0x1B 8 }
  Start-Sleep 2; Say "after $half" }
"slowest answer {0:n0} ms, hung: {1}, same process: {2}" -f $worst,[Hang]::IsHungAppWindow($dock),(-not $p.HasExited)
