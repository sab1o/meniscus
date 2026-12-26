# How long the dock's glass is missing for others who film the screen, as Discord does: asks Windows every millisecond
# whether a glass of ours is left out, and films a piece of an open panel with stripes moving behind it (only our own
# stripes are filmed). Real terminal; waits until nobody uses the PC. Writes target/dev/shares<-Name>.txt.
# -On: with "Show Meniscus in screen shares" turned on for as long as it takes.
param($Name='',[switch]$On)
$o="$PSScriptRoot\..\target\dev\shares$Name.txt"; Remove-Item $o -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing @'
using System;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;using System.Windows.Forms;using System.Threading;
public static class Sh{
 [DllImport("user32.dll")]static extern bool GetWindowDisplayAffinity(IntPtr h,out uint a);[DllImport("dwmapi.dll")]static extern int DwmFlush();[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern uint RegisterWindowMessage(string s);[DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static bool Tell(){return PostMessage((IntPtr)0xffff,RegisterWindowMessage("meniscus.changed"),IntPtr.Zero,IntPtr.Zero);}[DllImport("winmm.dll")]static extern uint timeBeginPeriod(uint n);
 public static bool Out(IntPtr[] g){foreach(var h in g){uint a;if(GetWindowDisplayAffinity(h,out a)&&a!=0)return true;}return false;}
 static void Paint(Graphics g,Form f,int y){g.Clear(Color.White);using(var b=new SolidBrush(Color.Crimson))using(var c=new SolidBrush(Color.Navy))for(int i=-160+y%160;i<f.Height;i+=160){g.FillRectangle(b,0,i,f.Width,50);g.FillRectangle(c,0,i+80,f.Width,30);}}
 static int crim=Color.Crimson.ToArgb(),navy=Color.Navy.ToArgb(),white=Color.White.ToArgb();
 static bool Bare(Bitmap b,Rectangle r){using(var g=Graphics.FromImage(b))g.CopyFromScreen(r.X,r.Y,0,0,b.Size);int n=0,all=0;for(int y=0;y<b.Height;y+=5)for(int x=0;x<b.Width;x+=5){int p=b.GetPixel(x,y).ToArgb();all++;if(p==crim||p==navy||p==white)n++;}return n>all*95/100;}
 public static string Run(Form f,IntPtr[] g,int ms,bool move,Rectangle film){timeBeginPeriod(1);bool stop=false;double gone=0,longest=0,last=0;int times=0,shots=0,bare=0;var w=Stopwatch.StartNew();
  var t=new Thread(()=>{double was=-1;double p=w.Elapsed.TotalMilliseconds;while(!stop){Thread.Sleep(1);double n=w.Elapsed.TotalMilliseconds;if(Out(g)){if(was<0){was=n;times++;}gone+=n-p;longest=Math.Max(longest,n-was);last=n;}else was=-1;p=n;}});t.Start();
  var c=new Thread(()=>{if(film.Width==0)return;using(var b=new Bitmap(film.Width,film.Height))while(!stop){shots++;if(Bare(b,film))bare++;Thread.Sleep(20);}});c.Start();
  var x=BufferedGraphicsManager.Current;x.MaximumBuffer=new Size(f.Width+1,f.Height+1);using(var h=f.CreateGraphics())using(var b=x.Allocate(h,f.ClientRectangle))while(w.ElapsedMilliseconds<ms){if(move){Paint(b.Graphics,f,(int)(w.ElapsedMilliseconds*1.2));b.Render(h);}DwmFlush();Application.DoEvents();}
  stop=true;t.Join();c.Join();return string.Format("left out {0:0.0} % of the time, {1} times, longest {2:0} ms, out at the end: {3}{4}",gone*100/ms,times,longest,Out(g),film.Width>0?string.Format("; filmed without glass {0} of {1}",bare,shots):"");}
}
'@
$until=(Get-Date).AddMinutes(20); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content $o "in use`ndone"; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Right-640),($s.Bottom-900),640,834)}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 500
$conf="$env:LOCALAPPDATA\Meniscus\meniscus.json"; $utf=New-Object Text.UTF8Encoding $false
function Put($v){ $t=[IO.File]::ReadAllText($conf,$utf); $k='"in_screen_shares"\s*:\s*(true|false)'; if($t -match $k){ $t=$t -replace $k,"`"in_screen_shares`": $v" }else{ $i=$t.IndexOf('{')+1; $t=$t.Insert($i,"`"in_screen_shares`": $v,") }; [IO.File]::WriteAllText($conf,$t,$utf); [void][Sh]::Tell(); Start-Sleep -m 700 }
if($On){ Put 'true' }
$g=[IntPtr[]]@([S]::All('meniscus.Glass') | %{$_}); $no=New-Object Drawing.Rectangle 0,0,0,0; $film=New-Object Drawing.Rectangle ($s.Right-330),($s.Bottom-420),200,200
& { "$($g.Count) glass windows"
"nothing moves     | " + [Sh]::Run($f,$g,3000,$false,$no)
"beside the dock   | " + [Sh]::Run($f,$g,3000,$true,$no)
PointAt ($s.Right-60) ($s.Bottom-36); Mark
"pointer on it     | " + [Sh]::Run($f,$g,3000,$true,$no)
Click ($s.Right-60) ($s.Bottom-36); Start-Sleep -m 200; PointAt ($s.Right-600) ($s.Bottom-500); Mark; Start-Sleep -m 900
"panel, moving     | " + [Sh]::Run($f,$g,8000,$true,$film)
"panel, stopped    | " + [Sh]::Run($f,$g,3000,$false,$film)
if(Alone){ Tap 0x1B; Mark }; Start-Sleep -m 500
"closed            | " + [Sh]::Run($f,$g,2000,$false,$no) } *>&1 | Out-String -Width 220 | Out-File $o -Encoding ascii
if($On){ Put 'false' }
$f.Close(); Add-Content $o 'done'
