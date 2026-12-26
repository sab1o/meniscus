# Step by step inside: how long after it was asked for each part of a Files window is done, with nothing made ready.
# The windows close themselves. Once nobody has touched the PC for a minute. Real terminal.
param([string]$Exe="$env:USERPROFILE\Meniscus\Meniscus.exe",[string]$At="$env:WINDIR\System32",[int]$Times=8,[string]$Out="$PSScriptRoot\..\target\dev\marks.txt")
. "$PSScriptRoot\mine.ps1"
$t=Get-Date; while(-not (Alone)){ if(((Get-Date)-$t).TotalMinutes -gt 9){'somebody is here; alldone'|Out-File $Out -Encoding utf8; exit}; Start-Sleep 3 }
$f="$env:TEMP\meniscus-marks.txt"; $env:MENISCUS_OPEN=$f; $all=[ordered]@{}
foreach($i in 1..$Times){ Remove-Item $f -EA 0; $p=Start-Process $Exe -ArgumentList '--files',"`"$At`"",'--since',([DateTime]::UtcNow.ToFileTimeUtc()) -PassThru; $null=$p.WaitForExit(10000)
 Get-Content $f -EA 0|%{ $ms,$w=$_ -split ' ',2; if(-not $all.Contains($w)){$all[$w]=@()}; $all[$w]+=[double]::Parse($ms,[Globalization.CultureInfo]::InvariantCulture) }; Start-Sleep -m 600 }
Remove-Item $f -EA 0; $o=@($all.Keys|%{ $v=@($all[$_]|sort); "{0,7:0.0} ms  ({1:0.0} to {2:0.0})  {3}" -f $v[[int][math]::Floor(($v.Count-1)/2)],$v[0],$v[-1],$_ }); $o+='alldone'; $o|Out-File $Out -Encoding utf8
