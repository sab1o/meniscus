# Our notification card with a real (silent, harmless) notification: whether it comes, how soon, whether the
# other pop-up stays away, whether it goes by itself, and what waiting costs. Only when nobody is at the computer.
param([string]$Exe, [string]$Out)
$quiet = [double](& "$PSScriptRoot\away.ps1")
if ($quiet -lt 45) { "someone is at the computer ($quiet s)"; exit 1 }
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type 'using System;using System.Diagnostics;using System.Threading;using System.Runtime.InteropServices;public static class Tt{
[DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindow(string c,string n);[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
static bool On(string c){var h=FindWindow(c,null);return h!=IntPtr.Zero&&IsWindowVisible(h);}
public static string Watch(int ms){var t=Stopwatch.StartNew();long ours=-1,gone=-1,other=0,first=-1;while(t.ElapsedMilliseconds<ms){bool a=On("meniscus.Toast"),b=On("meniscus.notify.toast");if(a&&ours<0)ours=t.ElapsedMilliseconds;if(!a&&ours>=0&&gone<0)gone=t.ElapsedMilliseconds;if(b){other++;if(first<0)first=t.ElapsedMilliseconds;}Thread.Sleep(2);}return "ours after "+ours+" ms, gone after "+gone+" ms; the other seen in "+other+" looks, first at "+first+" ms";}}'
[void][Tt]::SetProcessDPIAware()
$p = Start-Process $Exe -ArgumentList '--toasts', '26' -PassThru
Start-Sleep 3
$cpu = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 4; $p.Refresh()
"waiting for 4 s took $($p.TotalProcessorTime.TotalMilliseconds - $cpu) ms of the processor; private $([int]($p.PrivateMemorySize64/1MB)) MB"
$b = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
function shot($n) { $i = New-Object Drawing.Bitmap 460, 330; $g = [Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.Right - 460, $b.Bottom - 330, 0, 0, $i.Size); $i.Save("$Out-$n.png"); $g.Dispose(); $i.Dispose() }
& "$PSScriptRoot\..\target\dev\toast.ps1" -Raise -Buttons
[Tt]::Watch(500); shot 1
$c1 = $p.TotalProcessorTime.TotalMilliseconds; [Tt]::Watch(2500); shot 2; $p.Refresh()
"standing for 2.5 s took $($p.TotalProcessorTime.TotalMilliseconds - $c1) ms"
[Tt]::Watch(8000)
[Windows.UI.Notifications.ToastNotificationManager]::History.Remove('meniscus', 'test', '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe')
if (-not $p.WaitForExit(15000)) { $p.Kill() }
