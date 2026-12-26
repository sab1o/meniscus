# Drags the first app of the second screen's dock to the fourth place and back, by messages, with pictures.
cd $PSScriptRoot\..; . dev\seen.ps1
$h=[S]::All('meniscus.Dock')|?{$r=New-Object S+R;[void][S]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1
function Go($m,$x,$y,$w=0){[void][S]::PostMessage($h,$m,[IntPtr]$w,[IntPtr](($y -shl 16) -bor [int]$x))}
function Drag($a,$b,$n){ Go 0x200 $a 1042; Start-Sleep -m 500; Go 0x201 $a 1042 1
  for($i=1;$i -le 20;$i++){Go 0x200 ($a+($b-$a)*$i/20) 1042 1;Start-Sleep -m 16; if($i%7 -eq 0){Shot "tug$n$i" -1200 960 480 120}}
  Start-Sleep -m 200; Go 0x202 $b 1042; Start-Sleep -m 60; Shot "tug${n}8" -1200 960 480 120; Go 0x2A3 0 0; Start-Sleep -m 700; Shot "tug${n}9" -1200 960 480 120 }
Shot 'tug00' -1200 960 480 120; Drag 877 1013 1; Drag 1013 877 2
