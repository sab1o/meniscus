# Whether others see Meniscus while the screen is shared: plain copies of the screen, as a share takes them, while stripes
# move behind the clock's open panel. Counts those without its glass. Needs something that records (OBS, Discord). Keeps
# no picture. Real terminal; waits until nobody uses the PC. Writes target/dev/shared<-Name>.txt.
param($Name='')
$t="$PSScriptRoot\..\target\dev"; $o="$t\shared$Name.txt"; Remove-Item $o -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing @'
using System;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;using System.Windows.Forms;
public static class Sh{
 [DllImport("dwmapi.dll")]static extern int DwmFlush();
 static readonly int W=Color.White.ToArgb(),C=Color.Crimson.ToArgb(),N=Color.Navy.ToArgb();
 static void Paint(Graphics g,Form f,int y){g.Clear(Color.White);using(var b=new SolidBrush(Color.Crimson))using(var c=new SolidBrush(Color.Navy))for(int i=-160+y%160;i<f.Height;i+=160){g.FillRectangle(b,0,i,f.Width,50);g.FillRectangle(c,0,i+80,f.Width,30);}}
 // Nothing but the page: no glass over it.
 static bool Bare(Rectangle at){using(var p=new Bitmap(at.Width,at.Height,PixelFormat.Format32bppArgb)){using(var g=Graphics.FromImage(p))g.CopyFromScreen(at.Location,Point.Empty,at.Size,CopyPixelOperation.SourceCopy);
  var d=p.LockBits(new Rectangle(0,0,at.Width,at.Height),ImageLockMode.ReadOnly,PixelFormat.Format32bppArgb);var px=new int[at.Width*at.Height];Marshal.Copy(d.Scan0,px,0,px.Length);p.UnlockBits(d);
  int other=0;foreach(var v in px){var c=v|unchecked((int)0xff000000);if(c!=W&&c!=C&&c!=N)other++;}return other<px.Length/50;}}
 public static string Look(Form f,Rectangle at,int ms,bool moves){var x=BufferedGraphicsManager.Current;x.MaximumBuffer=new Size(f.Width+1,f.Height+1);var w=Stopwatch.StartNew();int all=0,bare=0;
  using(var g=f.CreateGraphics())using(var b=x.Allocate(g,f.ClientRectangle)){while(w.ElapsedMilliseconds<ms){if(moves||all==0){Paint(b.Graphics,f,(int)(w.ElapsedMilliseconds*1.2));b.Render(g);}DwmFlush();if(Bare(at))bare++;all++;Application.DoEvents();}}
  return string.Format("{0} pictures, {1} without our glass",all,bare);}
}
'@
$until=(Get-Date).AddMinutes(8); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content $o "in use`nalldone"; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Right-640),($s.Bottom-900),640,834)}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 500
$panel=New-Object Drawing.Rectangle ($s.Right-330),($s.Bottom-420),240,200
& { "nothing open (the page alone, all should be without): $([Sh]::Look($f,$panel,600,$true))"
Click ($s.Right-60) ($s.Bottom-36); Start-Sleep -m 200; PointAt ($s.Right-600) ($s.Bottom-500); Mark; Start-Sleep -m 1500
foreach($i in 1..3){ "panel open, scrolling: $([Sh]::Look($f,$panel,2500,$true))"; Start-Sleep -m 700 }
"panel open, still: $([Sh]::Look($f,$panel,1500,$false))"
Get-Process Meniscus | %{ "$([math]::Round($_.WorkingSet64/1MB)) MB" } } *>&1 | Out-String -Width 200 | Out-File $o -Encoding ascii
if(Alone){ Tap 0x1B; Mark }; $f.Close(); Add-Content $o 'alldone'
