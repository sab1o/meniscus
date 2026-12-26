# What the dock holds, and whose it is, while Start and the clock panel are open: each three times with a rest
# between. Only sizes are read.   & .\dev\inside.ps1 [-Name x]
param([string]$Name='')
$t="$PSScriptRoot\..\target\dev"; $out="$t\inside$Name.txt"; Remove-Item $out -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"; Add-Type -AssemblyName System.Windows.Forms
function Say($s){ $s | Out-File $out -Append -Encoding ascii }
$dock=[S]::All('meniscus.Dock')[0]; $id=0; [void][S]::GetWindowThreadProcessId($dock,[ref]$id)
$null=& "$PSScriptRoot\memory.ps1" -Id $id
function Look($what){ $w=[Diagnostics.Stopwatch]::StartNew(); $m=[Mem]::Of($id); Say "== $what ($($w.ElapsedMilliseconds) ms)"; Say (($m -split "`r?`n" | Select-Object -First 9) -join "`n"); Say (($m -split "`r?`n" | Where-Object { $_ -match '^all|private pages$|graphics driver$' } | Select-Object -Last 15) -join "`n") }
$until=(Get-Date).AddMinutes(9); while(!(Alone)){ if((Get-Date) -gt $until){ Say 'in use'; Say 'alldone'; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
foreach($i in 1..3){ if(!(Alone)){ Say 'stopped: in use'; break }
  Look "at rest $i"
  Tap 0x5B 20; Mark; Start-Sleep -m 350; Look "start open $i"
  if(Alone){ Tap 0x1B 15; Mark }; Start-Sleep -m 400; Look "start closed $i"; Start-Sleep 6
  if(!(Alone)){ Say 'stopped: in use'; break }
  Chord 0x5B 0x41; Mark; Start-Sleep -m 350; Look "control center open $i"; if(Alone){ Tap 0x1B 15; Mark }; Start-Sleep 6 }
Say 'alldone'
