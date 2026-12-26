# A button must answer at once after its panel closed. Clicks the clock, the Windows button and an app's menu.
cd $PSScriptRoot\..; . dev\seen.ps1
$code=@'
using System;using System.Drawing;using System.Drawing.Imaging;
public static class Px{public static long Sum(int x,int y,int w,int h){using(var b=new Bitmap(w,h)){using(var g=Graphics.FromImage(b))g.CopyFromScreen(x,y,0,0,b.Size);long s=0;for(int i=0;i<w;i+=7)for(int j=0;j<h;j+=7){var c=b.GetPixel(i,j);s+=c.R+c.G+c.B;}return s;}}}
'@
Add-Type $code -ReferencedAssemblies System.Drawing
Tap 0x1B; Start-Sleep -m 900
function Again($name,$x,$right,$px,$py){
  $rest=[Px]::Sum($px,$py,90,90); $out=@()
  foreach($gap in 90,250,500,900){
    PointAt $x 1044; Start-Sleep -m 60; Click $x 1044 -Right:$right; Start-Sleep -m 600; $o=[Px]::Sum($px,$py,90,90) -ne $rest
    Tap 0x1B; Start-Sleep -m $gap; Click $x 1044 -Right:$right; Start-Sleep -m 600; $a=[Math]::Abs([Px]::Sum($px,$py,90,90)-$rest) -gt 900
    $out+="${gap}ms $a"; Tap 0x1B; Start-Sleep -m 1500 }
  "$name : $($out -join ', ')" }
Again 'clock' 1865 $false 1700 500
Again 'windows' 789 $false 800 700
Again 'windows, right' 789 $true 830 650
Again 'app menu' 900 $true 870 850
