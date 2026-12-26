param($Dir,$Out,[string]$Items,[int]$Cols=2,[int]$W=760)
Add-Type -AssemblyName System.Drawing
$list = $Items -split ';' | ? { $_ }
$cells = foreach($i in $list){ $n,$x,$y,$cw,$ch = $i -split ','; ,@($n,[int]$x,[int]$y,[int]$cw,[int]$ch) }
$rows=[math]::Ceiling($cells.Count/$Cols); $hs=@(); $total=0
for($r=0;$r -lt $rows;$r++){ $m=0; for($c=0;$c -lt $Cols;$c++){ $k=$r*$Cols+$c; if($k -lt $cells.Count){ $h=[int]($W*$cells[$k][4]/$cells[$k][3]); if($h -gt $m){$m=$h} } }; $hs+=$m; $total+=$m+8 }
$b=New-Object Drawing.Bitmap ($Cols*($W+8)),$total; $g=[Drawing.Graphics]::FromImage($b); $g.InterpolationMode='HighQualityBicubic'; $g.Clear([Drawing.Color]::Black)
$y=0; for($r=0;$r -lt $rows;$r++){ for($c=0;$c -lt $Cols;$c++){ $k=$r*$Cols+$c; if($k -lt $cells.Count){ $q=$cells[$k]; $im=[Drawing.Image]::FromFile((Join-Path $Dir ($q[0]+'.png'))); $h=[int]($W*$q[4]/$q[3]); $g.DrawImage($im,(New-Object Drawing.Rectangle ($c*($W+8)),$y,$W,$h),(New-Object Drawing.Rectangle $q[1],$q[2],$q[3],$q[4]),'Pixel'); $im.Dispose() } }; $y+=$hs[$r]+8 }
$b.Save($Out); $g.Dispose(); $b.Dispose()
