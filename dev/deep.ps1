# Files in a folder with thousands of things: does it come to rest after a long scroll?
cd $PSScriptRoot\..; . dev\seen.ps1
$before=(Get-Process Meniscus).Id; Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" -ArgumentList '--files','C:\Windows\System32'; Start-Sleep 2; $p=Get-Process Meniscus | ? Id -notin $before | select -First 1; $p.Refresh(); $c=$p.TotalProcessorTime.TotalMilliseconds
Add-Type 'using System;using System.Runtime.InteropServices;public static class Hg{[DllImport("user32.dll")]public static extern void mouse_event(uint f,uint x,uint y,int d,UIntPtr e);}'
PointAt 1000 500; foreach($far in 30,120){ 1..$far | % {[Hg]::mouse_event(0x800,0,0,-480,[UIntPtr]::Zero); Start-Sleep -m 16}
1..5 | % { Start-Sleep 1; $p.Refresh(); $n=$p.TotalProcessorTime.TotalMilliseconds; "after $far notches, second $_ : $([int]($n-$c)) ms"; $c=$n } }
"mem $([int]($p.PrivateMemorySize64/1MB)) MB"; [S]::All('meniscus.Files') | % {[void][S]::PostMessage($_,0x10,[IntPtr]0,[IntPtr]0)}
