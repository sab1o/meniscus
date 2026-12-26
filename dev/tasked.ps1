# What the Task Manager takes while it is seen and nobody touches it: opens one, measures, closes it again.   -Name after
param([string]$Name='')
$o="$PSScriptRoot\..\target\dev\tasked$Name.txt"; Remove-Item $o -EA 0
. "$PSScriptRoot\seen.ps1"
$old=(Get-Process Meniscus).Id
Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" '--tasks'
foreach($i in 1..16){ Start-Sleep 1; $n=Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'" | % { $q=Get-Process -Id $_.ProcessId -EA 0; "$($_.ProcessId) [$(($_.CommandLine -split 'exe"?',2)[1].Trim())] '$($q.MainWindowTitle)' own $([math]::Round((Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($_.ProcessId)").WorkingSetPrivate/1MB,1)) cpu $([math]::Round($q.TotalProcessorTime.TotalMilliseconds))" }; Add-Content $o "$i s: $($n -join ' | ')" }
$p=Get-Process Meniscus|?{$_.MainWindowTitle -eq 'Task Manager'}|select -First 1
if($p){ $g=(Get-Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 5 -EA 0).CounterSamples|? InstanceName -like "pid_$($p.Id)_*"|Measure-Object CookedValue -Sum; Add-Content $o "gpu $($g.Sum)"; [void]$p.CloseMainWindow() }
Get-Content "$env:LOCALAPPDATA\Meniscus\meniscus.log" -Tail 2 | Add-Content $o
Add-Content $o 'closed'
