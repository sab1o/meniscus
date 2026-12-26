param($Dir)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W { [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();}
'@
[void][W]::SetProcessDPIAware()
$env:LOCALAPPDATA="$Dir\appdata"; New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null
$n=Start-Process target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe '--settings','--theme','dark' -PassThru; Start-Sleep -m 1200; $n.Refresh(); $h=$n.MainWindowHandle
"window $h title $($n.MainWindowTitle)"
function Tap($x,$y){ $l=[IntPtr]($y*65536+$x); [void][W]::PostMessage($h,0x200,0,$l); Start-Sleep -m 60; [void][W]::PostMessage($h,0x201,1,$l); Start-Sleep -m 80; [void][W]::PostMessage($h,0x202,0,$l); Start-Sleep -m 500 }
Tap 798 306; Tap 900 358; Tap 706 466
Get-Content "$env:LOCALAPPDATA\Meniscus\meniscus.json"
$b=New-Object Drawing.Bitmap 980,720; $g=[Drawing.Graphics]::FromImage($b); $dc=$g.GetHdc(); [void][W]::PrintWindow($h,$dc,2); $g.ReleaseHdc($dc); $b.Save("$Dir\real-settings.png")
[void][W]::PostMessage($h,0x200,0,[IntPtr](500*65536+500)); Start-Sleep 1; $n.Refresh(); $a=$n.TotalProcessorTime; Start-Sleep 2; $n.Refresh(); "idle ms $(($n.TotalProcessorTime-$a).TotalMilliseconds), MB $([int]($n.PrivateMemorySize64/1MB))"
Tap 939 40; Start-Sleep -m 500; $n.Refresh(); "closed by its own button: $($n.HasExited)"; if(-not $n.HasExited){$n.Kill()}
