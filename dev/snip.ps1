# Our snipping tool on the real screen, over a window of our own: how fast it is there, whether a frame drawn
# with the mouse is copied and kept, and whether the screen is free afterwards. Only when nobody is at the
# computer. What was on the clipboard is put back unseen, and the picture it made is taken away.
param([string]$Exe, [string]$Picture, [string]$Out)
$quiet = [double](& "$PSScriptRoot\away.ps1")
if ($quiet -lt 45) { "someone is at the computer ($quiet s)"; exit 1 }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type 'using System;using System.Text;using System.Runtime.InteropServices;public static class Sn{
[DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
[DllImport("user32.dll")]public static extern bool GetCursorPos(out System.Drawing.Point p);
[DllImport("user32.dll")]public static extern void mouse_event(uint f,int x,int y,uint d,UIntPtr e);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindow(string c,string n);
[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out System.Drawing.Rectangle r);
[DllImport("user32.dll")]public static extern IntPtr WindowFromPoint(System.Drawing.Point p);
[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);}' -ReferencedAssemblies System.Drawing
[void][Sn]::SetProcessDPIAware()
$was = New-Object System.Drawing.Point; [void][Sn]::GetCursorPos([ref]$was)
$kept = $null; try { $old = [Windows.Forms.Clipboard]::GetDataObject(); $kept = New-Object Windows.Forms.DataObject
    foreach ($f in 'UnicodeText', 'Rich Text Format', 'HTML Format', 'FileDrop') { if ($old.GetDataPresent($f)) { $kept.SetData($f, $old.GetData($f)) } }
    if ($old.GetDataPresent('Bitmap')) { $kept.SetData('Bitmap', $old.GetData('Bitmap')) } } catch {}
$view = Start-Process $Exe -ArgumentList '--view', "`"$Picture`"" -PassThru
Start-Sleep -Milliseconds 1500
$h = [Sn]::FindWindow('meniscus.View', [NullString]::Value)
$r = New-Object System.Drawing.Rectangle; [void][Sn]::GetWindowRect($h, [ref]$r)
# GetWindowRect gives right and bottom where a Rectangle has its size.
$cx = [int](($r.X + $r.Width) / 2); $cy = [int](($r.Y + $r.Height) / 2)
[void][Sn]::SetCursorPos($cx - 200, $cy - 100)
$env:MENISCUS_TIMES = '1'
$log = "$env:TEMP\meniscus-snip.txt"
$snip = Start-Process $Exe -ArgumentList '--snip' -PassThru -RedirectStandardOutput $log -WindowStyle Hidden
function shot($name) { $b = New-Object Drawing.Bitmap ($r.Width - $r.X), ($r.Height - $r.Y); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.X, $r.Y, 0, 0, $b.Size); $b.Save("$Out-$name.png"); $g.Dispose(); $b.Dispose() }
Start-Sleep -Milliseconds 900
"open: " + ([Sn]::FindWindow('meniscus.Snip', [NullString]::Value) -ne [IntPtr]::Zero)
[Sn]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60
foreach ($i in 1..12) { [void][Sn]::SetCursorPos($cx - 200 + $i * 30, $cy - 100 + $i * 20); Start-Sleep -Milliseconds 16 }
Start-Sleep -Milliseconds 120; shot 'drag'
[Sn]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 90; shot 'flies'
Start-Sleep -Milliseconds 900
$under = [Sn]::WindowFromPoint((New-Object System.Drawing.Point $cx, $cy))
"screen is free: " + ($under -eq $h)
try { $img = [Windows.Forms.Clipboard]::GetImage(); "copied: $($img.Width) x $($img.Height)"; $img.Save("$Out-copied.png") } catch { "nothing copied: $_" }
$s = [Sn]::FindWindow('meniscus.Snip', [NullString]::Value)
$a = [Windows.Forms.Screen]::FromPoint((New-Object System.Drawing.Point $cx, $cy)).WorkingArea
$b = New-Object Drawing.Bitmap 320, 260; $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($a.Right - 320, $a.Bottom - 260, 0, 0, $b.Size); $b.Save("$Out-corner.png"); $g.Dispose(); $b.Dispose()
[void][Sn]::SetCursorPos($was.X, $was.Y)
Start-Sleep -Milliseconds 6000
"gone by itself: " + $snip.HasExited
$snip.WaitForExit(3000) | Out-Null
$said = Get-Content $log; $said
$file = ($said | Where-Object { $_ -match '^kept (.+\.png) ' } | ForEach-Object { $Matches[1] })
if ($file -and (Test-Path -LiteralPath $file)) { "file: $((Get-Item -LiteralPath $file).Length) bytes"; Remove-Item -LiteralPath $file }
if ($kept -and $kept.GetFormats().Count) { [Windows.Forms.Clipboard]::SetDataObject($kept, $true) } else { [Windows.Forms.Clipboard]::Clear() }
[void][Sn]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
if (-not $view.WaitForExit(2000)) { $view.Kill() }
Remove-Item $log -ErrorAction SilentlyContinue
