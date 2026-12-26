param($Dir,$Pattern,$Out,[int]$Cols=3,[double]$Zoom=0.6,[string]$Crop='')
Add-Type -AssemblyName System.Drawing
$files = Get-ChildItem $Dir | ? Name -match $Pattern | Sort-Object Name
$files=@($files); $list = @(foreach($f in $files){ $b=[Drawing.Bitmap]::FromFile($f.FullName); if($Crop){$c=$Crop.Split(',')|%{[int]$_}; $n=$b.Clone((New-Object Drawing.Rectangle $c[0],$c[1],$c[2],$c[3]),'Format24bppRgb'); $b.Dispose(); $b=$n}; ,@($f.BaseName,$b)})
$w=[int]($list[0][1].Width*$Zoom);$h=[int]($list[0][1].Height*$Zoom);$rows=[math]::Ceiling($list.Count/$Cols)
$o=New-Object Drawing.Bitmap ($w*$Cols),($h*$rows);$g=[Drawing.Graphics]::FromImage($o);$g.InterpolationMode='HighQualityBicubic'
$font=New-Object Drawing.Font 'Segoe UI',10
for($i=0;$i -lt $list.Count;$i++){ $x=($i%$Cols)*$w;$y=[math]::Floor($i/$Cols)*$h; $g.DrawImage($list[$i][1],$x,$y,$w,$h); if($files.Count -gt 1){$g.FillRectangle([Drawing.Brushes]::Black,$x,$y,190,18);$g.DrawString($list[$i][0],$font,[Drawing.Brushes]::White,$x,$y)}; $list[$i][1].Dispose()}
$o.Save($Out,'Png')
