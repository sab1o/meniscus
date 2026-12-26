# The pointer comes quickly from the side onto the outermost icon of a dock that has rested: on the second screen, by
# messages, so that the mouse stays the user's. Needs install -Times. Tells how long after it came near each frame was
# and what it took.   & .\dev\wake.ps1 [-Name before] [-Rounds 4] [-Rest 11]
param([string]$Name='',[int]$Rounds=4,[int]$Rest=11,[int]$X=1062)
$t="$PSScriptRoot\..\target\dev"; $o="$t\wake$Name.txt"; Remove-Item $o -EA 0; . "$PSScriptRoot\seen.ps1"
$h=[S]::All('meniscus.Dock')|?{$r=New-Object S+R;[void][S]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1
$n=@(Get-Content "$t\times.txt" -EA 0).Count
function Go($m,$x,$y){[void][S]::PostMessage($h,$m,[IntPtr]0,[IntPtr](($y -shl 16) -bor $x))}
foreach($i in 1..$Rounds){ Go 0x2A3 0 0; Start-Sleep $Rest
  foreach($k in 1..12){ Go 0x200 ([int]($X+340-340*$k/12)) 1046; Start-Sleep -m 5 }
  if($i -eq 1){ foreach($j in 0..5){ Shot "wake$j" -1320 940 800 140; Start-Sleep -m 25 } } else { Start-Sleep -m 700 } }
Go 0x2A3 0 0; Start-Sleep -m 600
$at=0; $left=0
& { foreach($l in @(Get-Content "$t\times.txt" | select -Skip $n)){ $p=$l -split ' '; if($p[1] -eq 'near'){ $at=[int]$p[0]; $left=16; "--- near" } elseif($left -gt 0 -and $p[1] -eq 'dock'){ $left--; "+{0} ms: {1}" -f ([int]$p[0]-$at),(($p[2..($p.Count-1)]) -join ' ') } } } | Out-File $o -Encoding ascii -Width 300
Add-Content $o 'alldone'
