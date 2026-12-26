# Win+Shift+S on the running dock: how long until the frozen screen stands, and whether Escape takes it away.
# Only when nobody is at the computer. Takes no picture.
$quiet = [double](& "$PSScriptRoot\away.ps1")
if ($quiet -lt 45) { "someone is at the computer ($quiet s)"; exit 1 }
Add-Type 'using System;using System.Diagnostics;using System.Threading;using System.Runtime.InteropServices;public static class Sk{
[DllImport("user32.dll")]static extern void keybd_event(byte k,byte s,uint f,UIntPtr e);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindow(string c,string n);
[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
static void K(byte k,bool up){keybd_event(k,0,up?2u:0u,UIntPtr.Zero);}
static bool There(){var h=FindWindow("meniscus.Snip",null);return h!=IntPtr.Zero&&IsWindowVisible(h);}
public static string Go(){var front=GetForegroundWindow();K(0x5B,false);K(0x10,false);var t=Stopwatch.StartNew();K(0x53,false);
while(!There()&&t.ElapsedMilliseconds<3000)Thread.Sleep(1);var ms=t.Elapsed.TotalMilliseconds;bool there=There();
K(0x53,true);K(0x10,true);K(0x5B,true);Thread.Sleep(500);bool keys=GetForegroundWindow()==FindWindow("meniscus.Snip",null);
if(there&&keys){K(0x1B,false);K(0x1B,true);}Thread.Sleep(400);
return "there: "+there+" after "+ms.ToString("0")+" ms, has the keys: "+keys+", gone with Escape: "+!There()+", window in front again: "+(GetForegroundWindow()==front);}}'
1..3 | ForEach-Object { [Sk]::Go(); Start-Sleep -Milliseconds 700 }
