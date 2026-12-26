# Installs the last build once nobody has touched the PC for a minute, then measures it. It waits up to 25 minutes.
#   & .\dev\when_alone.ps1 -Name 9    or -Only, to install and measure nothing
param([string]$Name='', [switch]$Only)
. "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
$until=(Get-Date).AddMinutes(25)
while(-not (Alone)){ if((Get-Date) -gt $until){ Set-Content "$PSScriptRoot\..\target\dev\update.txt" "in use`r`nalldone"; return }; Start-Sleep 2 }
& "$PSScriptRoot\update.ps1"
if($Only){ return }
# What it makes ready 8 s after its start is there by then.
Start-Sleep 14
& "$PSScriptRoot\starts.ps1" -Name $Name
& "$PSScriptRoot\stress.ps1" -Name $Name
& "$PSScriptRoot\holds.ps1" -Name $Name -Deep
& "$PSScriptRoot\inside.ps1" -Name $Name
