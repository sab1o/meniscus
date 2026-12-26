param($Out)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class K {
 [DllImport("user32.dll")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e);
 [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l); delegate bool P(IntPtr h, IntPtr l);
 [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 public struct R { public int l,t,r,b; }
 public static List<IntPtr> Floats() { var o=new List<IntPtr>(); EnumWindows((h,l)=>{ var s=new StringBuilder(99); GetClassName(h,s,99); if(s.ToString()=="meniscus.Float"&&IsWindowVisible(h)) o.Add(h); return true; }, IntPtr.Zero); return o; }
}
'@
[void][K]::SetProcessDPIAware()
function D($v){[K]::keybd_event($v,0,0,[UIntPtr]::Zero)}; function U($v){[K]::keybd_event($v,0,2,[UIntPtr]::Zero)}
function T($v){D $v; Start-Sleep -m 30; U $v}
function Shot($name){ foreach($h in [K]::Floats()){ $r=New-Object K+R; [void][K]::GetWindowRect($h,[ref]$r); $b=New-Object Drawing.Bitmap ($r.r-$r.l),($r.b-$r.t); $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.l,$r.t,0,0,$b.Size); $b.Save("$Out\$name.png"); "$name shown $($b.Width)x$($b.Height)"; } if(-not [K]::Floats().Count){"$name none shown"} }
$front=[K]::GetForegroundWindow()
try { D 0x12; Start-Sleep -m 30; T 9; Start-Sleep -m 700; Shot 'real-switcher'; T 0x1B } finally { U 0x12 }
Start-Sleep -m 600; "after Esc: floats $([K]::Floats().Count), same window in front: $($front -eq [K]::GetForegroundWindow())"
try { D 0x5B; Start-Sleep -m 30; T 0x56 } finally { U 0x5B }
Start-Sleep -m 900; Shot 'real-clips'; T 0x1B; Start-Sleep -m 700
"after Esc: floats $([K]::Floats().Count), same window in front: $($front -eq [K]::GetForegroundWindow())"
