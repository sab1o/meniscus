# How soon the dock shows that a window was dragged past it: a black window of its own goes over the dock of the first
# screen and away again. Real terminal; waits until nobody uses the PC. Writes target/dev/dragged<-Name>.txt.
param($Name='')
$t="$PSScriptRoot\..\target\dev"; $o="$t\dragged$Name.txt"; Set-Content $o $null; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
# The dock as it is now, and how far two such pictures are apart. While the dock itself looks behind it, it is in no
# picture of the screen: what counts is which of the two it is more like.
function Look { $b=New-Object Drawing.Bitmap 240,50; $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($mid-120,$s.Bottom-60,0,0,$b.Size); $v=foreach($i in 0..29){foreach($j in 0..9){$c=$b.GetPixel($i*8+4,$j*5+2);$c.R+$c.G+$c.B}}; $g.Dispose();$b.Dispose(); ,$v }
function Apart($a,$b){ $n=0; for($i=0;$i -lt $a.Count;$i++){ $n+=[math]::Abs($a[$i]-$b[$i]) }; $n/$a.Count/3 }
$until=(Get-Date).AddMinutes(9); while(!(Alone)){ if((Get-Date) -gt $until){ Add-Content $o 'the PC was in use'; Add-Content $o 'done'; return }; Start-Sleep 2 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $mid=$s.Left+$s.Width/2
$back=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=$s;BackColor='White'}
$back.Height-=1; $back.Show()
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($mid-450),($s.Top+20),900,500);BackColor='Black'}
$f.Show(); $f.Activate(); [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 300
# Only the window in front is followed, and Windows brings one of a script there by a click alone.
if(!(Alone)){ $f.Close(); $back.Close(); Add-Content $o 'the PC was in use'; Add-Content $o 'done'; return }
Click $mid ($s.Top+250); Mark; foreach($i in 1..200){ [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 10 }
Add-Type -Namespace D -Name W -MemberDefinition '[DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();'
Add-Content $o "in front: $([D.W]::GetForegroundWindow() -eq $f.Handle)"
function Drag($from,$to,$ms){ $w=[Diagnostics.Stopwatch]::StartNew(); while($w.ElapsedMilliseconds -lt $ms){ $f.Top=$from+($to-$from)*$w.ElapsedMilliseconds/$ms; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 6 }; $f.Top=$to; [Windows.Forms.Application]::DoEvents() }
& { $clear=Look
Drag ($s.Top+20) ($s.Bottom-400) 500; Start-Sleep 2; $old=Look; $full=Apart $old $clear; "the window behind changes the dock by $([math]::Round($full,1)) of 255"
foreach($n in 1..3){
 # Away from the dock at once, then moved on for 1.5 s above it.
 $f.Top=$s.Top+300; $w=[Diagnostics.Stopwatch]::StartNew(); $at=0
 while($w.ElapsedMilliseconds -lt 3000){ if($w.ElapsedMilliseconds -lt 1500){ $f.Top=$s.Top+300-[int]($w.ElapsedMilliseconds/8) }; [Windows.Forms.Application]::DoEvents(); $when=$w.ElapsedMilliseconds; $now=Look; if((Apart $now $old) -lt (Apart $now $clear)){ $at=$when }; Start-Sleep -m 5 }
 "dragged away: the dock still showed it $at ms later"
 Drag ($s.Top+100) ($s.Bottom-400) 300; Start-Sleep 1 }
} *>&1 | Out-String | Out-File $o -Append -Encoding ascii
$f.Close(); $back.Close(); Add-Content $o 'done'
