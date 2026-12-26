# How busy the graphics card is with us while the desktop is right-clicked over and over.
$j=Start-Job { & "$using:PSScriptRoot\spam.ps1" -Seconds 7 }; Start-Sleep 3
$ids=(Get-Process Meniscus).Id; $s=(Get-Counter '\GPU Engine(*engtype_3D)\Utilization Percentage' -SampleInterval 2 -MaxSamples 1).CounterSamples
$by=$s | group { if($_.InstanceName -match 'pid_(\d+)_'){ $n=(Get-Process -Id $matches[1] -EA 0).ProcessName; $n } }
$by | % { [pscustomobject]@{app=$_.Name;gpu=[math]::Round(($_.Group | measure CookedValue -Sum).Sum,1)} } | ? gpu -gt 0.2 | sort gpu -Desc | ft -a
Receive-Job $j -Wait | select -First 1
