# Whether the glass of an open menu follows what changes behind it. Opens the clock's panel over a window of its own that
# changes from red to blue, once nobody has used the PC for a minute. Real terminal.
$t="$PSScriptRoot\..\target\dev"; $o="$t\behind.txt"; Set-Content $o $null; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
function Colour($x,$y){ $b=New-Object Drawing.Bitmap 24,24; $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($x,$y,0,0,$b.Size); $r=0;$l=0; foreach($i in 2,8,14,20){foreach($j in 2,8,14,20){$c=$b.GetPixel($i,$j);$r+=$c.R;$l+=$c.B}}; $g.Dispose();$b.Dispose(); "red $([int]($r/16)) blue $([int]($l/16))" }
$until=(Get-Date).AddMinutes(9); while(!(Alone)){ if((Get-Date) -gt $until){ Add-Content $o 'the PC was in use'; Add-Content $o 'done'; return }; Start-Sleep 2 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Right-640),($s.Bottom-800),640,800);BackColor='Red'}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 700
Click ($s.Right-60) ($s.Bottom-36); Mark; Start-Sleep -m 1200
$x=$s.Right-250; $y=$s.Bottom-110
& { "open over red: $(Colour $x $y)"
$f.BackColor='Blue'; $f.Refresh(); [Windows.Forms.Application]::DoEvents(); $w=[Diagnostics.Stopwatch]::StartNew()
foreach($m in 60,150,300,500,1000){ while($w.ElapsedMilliseconds -lt $m){Start-Sleep -m 5}; "$($w.ElapsedMilliseconds) ms after blue: $(Colour $x $y)" }; $seen=@{}; $n=0; $w.Restart(); while($w.ElapsedMilliseconds -lt 1500){ $v=[int]($w.ElapsedMilliseconds/6); $f.BackColor=[Drawing.Color]::FromArgb($v,0,255-$v); $f.Refresh(); [Windows.Forms.Application]::DoEvents(); $seen[(Colour $x $y)]=1; $n++ }; "changing all the time for 1.5 s: $($seen.Count) different looks in $n pictures"; $f.BackColor="Blue"; $f.Refresh(); [Windows.Forms.Application]::DoEvents(); Start-Sleep 2; $gone=0; $was=Colour $x $y; foreach($i in 1..60){ if((Colour $x $y) -ne $was){$gone++}; Start-Sleep -m 40 }; "of 60 pictures while calm, without the glass: $gone"
$p=Get-Process Meniscus; $a=($p|%{$_.TotalProcessorTime.TotalMilliseconds}|measure -Sum).Sum; Start-Sleep 4; $p|%{$_.Refresh()}; $z=($p|%{$_.TotalProcessorTime.TotalMilliseconds}|measure -Sum).Sum; "open and nothing changing: $([math]::Round(($z-$a)/40/[Environment]::ProcessorCount,2)) % of the processor"
} *>&1 | Out-String | Out-File $o -Append -Encoding ascii
if(Alone){ Tap 0x1B; Mark }; Start-Sleep -m 900
# The menu of the start button turns into Run, and Run has the keys at once: not the field of the window below.
Add-Type 'using System;using System.Runtime.InteropServices;public static class Rg{[DllImport("gdi32.dll")]static extern IntPtr CreateRectRgn(int a,int b,int c,int d);[DllImport("user32.dll")]static extern int GetWindowRgn(IntPtr h,IntPtr r);[DllImport("gdi32.dll")]static extern int GetRegionData(IntPtr r,int n,int[] d);public static int[] Of(IntPtr h){var r=CreateRectRgn(0,0,0,0);GetWindowRgn(h,r);int n=GetRegionData(r,0,null);var d=new int[Math.Max(n/4,8)];GetRegionData(r,n,d);return d;}}'
function Boxes($h){ $d=[Rg]::Of($h); for($i=8;$i+3 -lt $d.Length;$i+=4){ [pscustomobject]@{l=$d[$i];t=$d[$i+1];r=$d[$i+2];b=$d[$i+3]} } }
& { $f.BackColor='DimGray'; $k=New-Object Windows.Forms.TextBox; $f.Controls.Add($k); $f.Left=$s.Left+200; $f.Activate(); [void]$k.Focus(); [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 400
$dock=[S]::All('meniscus.Dock') | ?{ $r=New-Object 'S+R'; [void][S]::GetWindowRect($_,[ref]$r); $r.l -eq $s.Left -and $r.t -eq $s.Top -and @(Boxes $_).Count } | select -First 1
$left=(Boxes $dock | ? b -gt ($s.Height-50) | measure l -Minimum).Minimum; "dock begins at $left"
if($left -and (Alone)){ Click ($left+22) ($s.Bottom-34) -Right; Mark; Start-Sleep -m 900
$b=@(Boxes $dock); $top=($b|measure t -Minimum).Minimum; $l=($b | ? t -lt ($top+200) | measure l -Minimum).Minimum; "menu at $l,$top"
$at=[math]::Max(0,$left-80); Click ($l+203) ($top+30)
foreach($g in 0..4){ Shot "live-run-$g" $at ($s.Bottom-620) 760 620; Start-Sleep -m $(if($g -eq 3){500}else{25}) }; Mark
if(Alone){ foreach($v in 0x5A,0x5A){ Tap $v }; Mark; Start-Sleep -m 300; [Windows.Forms.Application]::DoEvents(); Shot 'live-run-typed' $at ($s.Bottom-620) 760 620; "typed into the window below: '$($k.Text)'"; Tap 0x1B; Mark } } } *>&1 | Out-String | Out-File $o -Append -Encoding ascii
$f.Close(); Start-Sleep 2; Shot "strip" ($s.Left+780) ($s.Bottom-80) 1140 80; Add-Content $o 'done'
