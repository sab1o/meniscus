# Installs the timing build, sees how the outermost icon wakes, and puts the plain build back.   & .\dev\woke.ps1 -Name 2
param([string]$Name='')
powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\install.ps1" -Times *> "$PSScriptRoot\..\target\dev\install-times.txt"
if ($LASTEXITCODE) { throw "It was not installed: target\dev\install-times.txt" }
Start-Sleep 6
& "$PSScriptRoot\wake.ps1" -Name $Name -Rounds 3 -Rest 5
& "$PSScriptRoot\update.ps1"
