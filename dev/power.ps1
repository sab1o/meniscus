# The Shut down question of Start on the second screen, by messages: pictures while it comes and goes.
# Only after install -Times: then nothing is really shut down.
param([int]$X=0,[int]$Y=0)
cd $PSScriptRoot\..; . dev\seen.ps1
$h=[S]::All('meniscus.Dock')|?{$r=New-Object S+R;[void][S]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1
function Go($m,$x,$y,$w=0){[void][S]::PostMessage($h,$m,[IntPtr]$w,[IntPtr](($y -shl 16) -bor $x))}
function Tick($x,$y){Go 0x200 $x $y;Start-Sleep -m 30;Go 0x201 $x $y 1;Start-Sleep -m 40;Go 0x202 $x $y}
$left=[int](960-6*45/2)-30
Tick $script:left 1040; Start-Sleep -m 900; Shot 'power' -1920 300 1920 780
if($X){
  Tick $X $Y; for($i=0;$i -lt 8;$i++){ Shot "pow$i" (-1920+$X-240) ($Y-40) 300 80; Start-Sleep -m 12 }
  Start-Sleep -m 500; Shot 'pow8' (-1920+$X-240) ($Y-40) 300 80
  Tick ($X-155) $Y; for($i=9;$i -lt 16;$i++){ Shot "pow$i" (-1920+$X-240) ($Y-40) 300 80; Start-Sleep -m 12 } }
Tick 300 200
