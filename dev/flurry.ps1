# Opens and closes the clock's panel twenty times, quickly, with something moving behind it: the dock must answer all along.
$t="$PSScriptRoot\..\target\dev"; Remove-Item "$t\flurry.txt" -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"; Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System;using System.Runtime.InteropServices;public static class An{[DllImport("user32.dll")]static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint f,uint t,out IntPtr r);public static double Ms(IntPtr h){IntPtr r;var w=System.Diagnostics.Stopwatch.StartNew();var ok=SendMessageTimeout(h,0,IntPtr.Zero,IntPtr.Zero,2,3000,out r)!=IntPtr.Zero;return ok?w.Elapsed.TotalMilliseconds:9999;}}'
$until=(Get-Date).AddMinutes(6); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content "$t\flurry.txt" "in use`ndone"; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $was=(Get-Process Meniscus).Id -join ','
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Right-640),($s.Bottom-900),640,834)}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; $dock=@([S]::All('meniscus.Dock')); $all=@()
foreach($i in 1..40){ if(!(Alone)){break}; Click ($s.Right-60) ($s.Bottom-36); Mark; foreach($j in 0..(3+$i%7)){ $f.BackColor=[Drawing.Color]::FromArgb(($i*37+$j*60)%256,($j*50)%256,90); $f.Refresh(); [Windows.Forms.Application]::DoEvents(); foreach($d in $dock){ $all+=[An]::Ms($d) }; Start-Sleep -m 20 } }
Start-Sleep 1; $f.Close(); Start-Sleep 14
Set-Content "$t\flurry.txt" "looks $($all.Count), slowest answer $([math]::Round(($all|measure -Max).Maximum)) ms, same programs: $($was -eq ((Get-Process Meniscus).Id -join ','))`ndone"
