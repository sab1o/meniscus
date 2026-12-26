# How long until a window that opens without the focus can be seen, with our desktop active.
cd $PSScriptRoot\..; . dev\seen.ps1; Add-Type -A System.Drawing
function Px($x,$y){ $b=New-Object Drawing.Bitmap 1,1; $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($x,$y,0,0,$b.Size); $c=$b.GetPixel(0,0).ToArgb(); $g.Dispose();$b.Dispose(); $c }
foreach($d in 'C:\Windows\System32',"$PWD\target\dev",'C:\Windows\System32'){
  Click 1300 700; Start-Sleep -m 500; $f=Front; $was=Px 500 600; $w=[Diagnostics.Stopwatch]::StartNew()
  Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" -ArgumentList '--files',"`"$d`""
  while((Px 500 600) -eq $was -and $w.ElapsedMilliseconds -lt 4000){Start-Sleep -m 8}; "$d : seen after $($w.ElapsedMilliseconds) ms (front was $f)"
  Start-Sleep -m 400; [S]::All('meniscus.Files') | % {[void][S]::PostMessage($_,0x10,[IntPtr]0,[IntPtr]0)}; Start-Sleep -m 700 }
