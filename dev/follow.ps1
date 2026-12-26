# How closely the glass of an open panel follows what moves behind it: pictures a second, the delay of the first, and
# the processor's share. Stripes move behind the clock's panel at the pace of the screen. Real terminal; waits until
# nobody uses the PC. Writes target/dev/follow<-Name>.txt.
param($Name='')
$t="$PSScriptRoot\..\target\dev"; $o="$t\follow$Name.txt"; Remove-Item $o -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing @'
using System;using System.Diagnostics;using System.Drawing;using System.Runtime.InteropServices;using System.Windows.Forms;using System.Collections.Generic;
public static class Fo{
 [DllImport("dwmapi.dll")]static extern int DwmFlush();[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetProp(IntPtr h,string n);
 public static int N(IntPtr h){return (int)GetProp(h,"meniscus.laid");}
 static void Paint(Graphics g,Form f,int y){g.Clear(Color.White);using(var b=new SolidBrush(Color.Crimson))using(var c=new SolidBrush(Color.Navy))for(int i=-160+y%160;i<f.Height;i+=160){g.FillRectangle(b,0,i,f.Width,50);g.FillRectangle(c,0,i+80,f.Width,30);}}
 public static string Scroll(Form f,IntPtr dock,int ms){var x=BufferedGraphicsManager.Current;x.MaximumBuffer=new Size(f.Width+1,f.Height+1);var w=Stopwatch.StartNew();int n0=N(dock),frames=0;double first=-1;
  using(var g=f.CreateGraphics())using(var b=x.Allocate(g,f.ClientRectangle)){while(w.ElapsedMilliseconds<ms){Paint(b.Graphics,f,(int)(w.ElapsedMilliseconds*1.2));b.Render(g);frames++;if(first<0){var s=Stopwatch.StartNew();while(N(dock)==n0&&s.ElapsedMilliseconds<400)System.Threading.Thread.Sleep(0);first=s.Elapsed.TotalMilliseconds;}DwmFlush();Application.DoEvents();}}
  return string.Format("page {0:0}/s, glass {1:0}/s, first after {2:0} ms",frames*1000.0/w.ElapsedMilliseconds,(N(dock)-n0)*1000.0/w.ElapsedMilliseconds,first);}
}
'@
$until=(Get-Date).AddMinutes(8); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content $o "in use`ndone"; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Right-640),($s.Bottom-900),640,834)}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 500
$dock=[S]::All('meniscus.Dock') | ?{ $r=New-Object 'S+R'; [void][S]::GetWindowRect($_,[ref]$r); $r.l -eq $s.Left -and $r.t -eq $s.Top } | %{$_}
$dock=@($dock)[0]
function Cpu{ (Get-Process Meniscus | %{$_.TotalProcessorTime.TotalMilliseconds} | measure -Sum).Sum }
function Share($what,$do){ $w=[Diagnostics.Stopwatch]::StartNew(); $a=Cpu; $r=& $do; $z=Cpu; "$what | processor $([math]::Round(($z-$a)/$w.ElapsedMilliseconds*100/[Environment]::ProcessorCount,2)) % | $r" }
& { Share 'nothing open, scrolling' { [Fo]::Scroll($f,$dock,2500) }
Click ($s.Right-60) ($s.Bottom-36); Start-Sleep -m 200; PointAt ($s.Right-600) ($s.Bottom-500); Mark; Start-Sleep -m 1800
foreach($i in 1..3){ Share 'panel open, scrolling' { [Fo]::Scroll($f,$dock,2500) }; Start-Sleep -m 700 }
Shot "follow$Name" ($s.Right-640) ($s.Bottom-1000) 640 1000
Share 'panel open, nothing moves' { Start-Sleep 5 }
Get-Process Meniscus | %{ "$([math]::Round($_.WorkingSet64/1MB)) MB" } } *>&1 | Out-String -Width 200 | Out-File $o -Encoding ascii
if(Alone){ Tap 0x1B; Mark }; $f.Close(); Add-Content $o 'done'
