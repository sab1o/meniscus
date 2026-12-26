# What the first moments look like: a page is already scrolling when the menu of the desktop, or the clock's panel, opens over
# it. Tells when the glass showed the first new picture and the longest it stood still in the first 1.5 s.
param($Name='')
$t="$PSScriptRoot\..\target\dev"; $o="$t\first$Name.txt"; Remove-Item $o -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"; Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing @'
using System;using System.Diagnostics;using System.Drawing;using System.Runtime.InteropServices;using System.Windows.Forms;using System.Collections.Generic;
public static class Fi{
 [DllImport("dwmapi.dll")]static extern int DwmFlush();[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetProp(IntPtr h,string n);
 [DllImport("user32.dll")]static extern bool SetCursorPos(int x,int y);[DllImport("user32.dll")]static extern void mouse_event(uint f,int x,int y,int d,UIntPtr e);
 public static string Go(Form f,IntPtr dock,int x,int y,bool right){var c=BufferedGraphicsManager.Current;c.MaximumBuffer=new Size(f.Width+1,f.Height+1);var w=Stopwatch.StartNew();var at=new List<double>();int n=-1;double click=-1;int step=0;
  using(var g=f.CreateGraphics())using(var b=c.Allocate(g,f.ClientRectangle))using(var p=new SolidBrush(Color.Crimson)){while(click<0||w.Elapsed.TotalMilliseconds-click<1600){double ms=w.Elapsed.TotalMilliseconds;
   if(step==0&&ms>300){SetCursorPos(x,y);mouse_event(1,0,0,0,UIntPtr.Zero);step=1;}else if(step==1&&ms>380){mouse_event(right?8u:2u,0,0,0,UIntPtr.Zero);step=2;}else if(step==2&&ms>410){n=(int)GetProp(dock,"meniscus.laid");mouse_event(right?16u:4u,0,0,0,UIntPtr.Zero);click=w.Elapsed.TotalMilliseconds;step=3;}
   b.Graphics.Clear(Color.White);for(int i=-160+(int)(ms*1.2)%160;i<f.Height;i+=160)b.Graphics.FillRectangle(p,0,i,f.Width,60);b.Render(g);DwmFlush();Application.DoEvents();
   if(step==3){int m=(int)GetProp(dock,"meniscus.laid");if(m!=n){n=m;at.Add(w.Elapsed.TotalMilliseconds-click);}}}}
  double gap=0,where=0;for(int i=1;i<at.Count;i++)if(at[i]-at[i-1]>gap){gap=at[i]-at[i-1];where=at[i-1];}
  return at.Count==0?"never":string.Format("first after {0:0} ms, then {1} pictures, longest still {2:0} ms (at {3:0})",at[0],at.Count,gap,where);}
}
'@
$until=(Get-Date).AddMinutes(8); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content $o "in use`ndone"; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$dock=@([S]::All('meniscus.Dock') | ?{ $r=New-Object 'S+R'; [void][S]::GetWindowRect($_,[ref]$r); $r.l -eq $s.Left -and $r.t -eq $s.Top })[0]
& { foreach($i in 1..4){ $right=$i%2 -eq 1; if(!(Alone)){break}
$l=if($right){$s.Left+100}else{$s.Right-640}
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle $l,($s.Bottom-900),640,834)}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents()
$r=if($right){ [Fi]::Go($f,$dock,$s.Left+250,$s.Bottom-24,$true) }else{ [Fi]::Go($f,$dock,$s.Right-60,$s.Bottom-36,$false) }; Mark
"$(if($right){'right click'}else{'clock'}): $r"; if($i -lt 3){Shot "first$i" $l ($s.Bottom-900) 640 900}
if(Alone){ Tap 0x1B; Mark }; Start-Sleep -m 1200; $f.Close(); Start-Sleep -m 600 } } *>&1 | Out-String -Width 200 | Out-File $o -Encoding ascii
Add-Content $o 'done'
