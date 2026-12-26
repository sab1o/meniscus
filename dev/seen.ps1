# Pictures of windows and real input for hand tests. Dot-source it: . dev/seen.ps1
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @'
using System;using System.Text;using System.Diagnostics;using System.Collections.Generic;using System.Drawing;using System.Runtime.InteropServices;
public static class S{
 delegate bool P(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);
 [DllImport("user32.dll")]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")]public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")]public static extern void mouse_event(uint f,int x,int y,int d,UIntPtr e);
 [DllImport("user32.dll")]public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 public struct R{public int l,t,r,b;}[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out R r);
 public static string Class(IntPtr h){var s=new StringBuilder(99);GetClassName(h,s,99);return s.ToString();}
 public static string Text(IntPtr h){var s=new StringBuilder(200);GetWindowText(h,s,200);return s.ToString();}
 public static List<IntPtr> All(string c){var o=new List<IntPtr>();EnumWindows((h,l)=>{if(Class(h)==c)o.Add(h);return true;},IntPtr.Zero);return o;}
 public static double Until(string c,bool on,int ms){var w=Stopwatch.StartNew();while(w.ElapsedMilliseconds<ms){bool any=false;foreach(var h in All(c))any|=IsWindowVisible(h);if(any==on)return w.Elapsed.TotalMilliseconds;}return -1;}
 public static double Front(IntPtr not,int ms){var w=Stopwatch.StartNew();while(w.ElapsedMilliseconds<ms){var h=GetForegroundWindow();if(h!=not&&h!=IntPtr.Zero)return w.Elapsed.TotalMilliseconds;}return -1;}
}
'@
[void][S]::SetProcessDPIAware()
function PointAt($x,$y){[void][S]::SetCursorPos($x,$y);[S]::mouse_event(1,0,0,0,[UIntPtr]::Zero)}
function Down($r){[S]::mouse_event($(if($r){8}else{2}),0,0,0,[UIntPtr]::Zero)}
function Up($r){[S]::mouse_event($(if($r){16}else{4}),0,0,0,[UIntPtr]::Zero)}
function Click($x,$y,[switch]$Right){PointAt $x $y;Start-Sleep -m 60;Down $Right;Start-Sleep -m 40;Up $Right}
function KD($v){[S]::keybd_event($v,0,0,[UIntPtr]::Zero)};function KU($v){[S]::keybd_event($v,0,2,[UIntPtr]::Zero)}
function Tap($v,$hold=30){KD $v;Start-Sleep -m $hold;KU $v}
function Chord($a,$b){KD $a;Start-Sleep -m 25;Tap $b;Start-Sleep -m 25;KU $a}
function Shot($name,$x=0,$y=0,$w=1920,$h=1080){$b=New-Object Drawing.Bitmap $w,$h;$g=[Drawing.Graphics]::FromImage($b);$g.CopyFromScreen($x,$y,0,0,$b.Size);$b.Save("$PSScriptRoot\..\target\dev\$name.png");$g.Dispose();$b.Dispose()}
function Front{ $h=[S]::GetForegroundWindow(); "$([S]::Class($h)) | $([S]::Text($h))" }

