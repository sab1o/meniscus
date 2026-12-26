# Opens the desktop menu on the second screen and its "Sort by" pane, over a window, and takes a picture.
cd $PSScriptRoot\..; . dev\seen.ps1
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Sd{public struct R{public int l,t,r,b;}[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);}
'@
function Left($c){[S]::All($c)|?{$r=New-Object Sd+R;[void][Sd]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1}
function At($x,$y){[IntPtr](($y -shl 16) -bor $x)}
$desk=Left 'meniscus.Desktop'; $dock=Left 'meniscus.Dock'
[void][Sd]::PostMessage($desk,0x205,[IntPtr]0,(At 700 250)); Start-Sleep -m 700
[void][Sd]::PostMessage($dock,0x200,[IntPtr]0,(At 800 310)); Start-Sleep -m 80; [void][Sd]::PostMessage($dock,0x200,[IntPtr]0,(At 806 312)); Start-Sleep -m 900
Shot 'side' -1300 180 700 620
[void][Sd]::PostMessage($dock,0x201,[IntPtr]1,(At 1500 850));[void][Sd]::PostMessage($dock,0x202,[IntPtr]0,(At 1500 850))
