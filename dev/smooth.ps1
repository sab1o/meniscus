# How long the live dock's frames take while everything it has is opened, one after the other and quickly: installs
# with times, runs stress.ps1, and installs without them again.   & .\dev\smooth.ps1 [-Name x]
param([string]$Name='')
$t="$PSScriptRoot\..\target\dev"; $out="$t\smooth$Name.txt"; Remove-Item $out -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
$until=(Get-Date).AddMinutes(20); while(!(Alone)){ if((Get-Date) -gt $until){ 'in use','alldone' | Set-Content $out; return }; Start-Sleep 1 }
powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\install.ps1" -Times *> "$t\install.txt"
if ($LASTEXITCODE) { 'not installed: install.txt','alldone' | Set-Content $out; exit 1 }
Start-Sleep 16; & "$PSScriptRoot\stress.ps1" -Name "$Name-times"
Copy-Item "$t\times.txt" "$t\times$Name.txt" -Force
& "$PSScriptRoot\update.ps1"
$f=foreach($l in Get-Content "$t\times$Name.txt"){ if($l -match '^\d+ dock dt \S+ (\S+) (\S+) (\S+)'){ [double]$matches[3] } }
$f=@($f | Sort-Object); function At($p){ $f[[int](($f.Count-1)*$p)] }
"$($f.Count) frames of the dock: middle $(At .5), 99 % $(At .99), 99.9 % $(At .999), worst $(At 1) ms; $(@($f | ? { $_ -gt 6 }).Count) over 6 ms",'alldone' | Set-Content $out
