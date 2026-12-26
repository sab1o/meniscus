# Installs the last build and tells how it went. In a real terminal, not a sandboxed shell. Ends with "alldone".
$at="$PSScriptRoot\..\target\dev"; $null=New-Item -ItemType Directory -Force $at; $o="$at\update.txt"; Set-Content $o $null
powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\install.ps1" *> "$at\install.txt"
Start-Sleep 8; . "$PSScriptRoot\seen.ps1"
& { Get-Content "$at\install.txt" | select -Last 3
$t=Get-ScheduledTask Meniscus -EA 0; if($t){"task: $($t.State) prio $($t.Settings.Priority) $($t.Actions[0].Execute) $($t.Actions[0].Arguments) for $($t.Triggers[0].UserId) level $($t.Principal.RunLevel)"}else{'no task'}
foreach($k in 'Shell_TrayWnd','Shell_SecondaryTrayWnd'){foreach($h in [S]::All($k)){"$k visible $([S]::IsWindowVisible($h))"}}
Get-Process Meniscus|%{"$($_.Id) $([math]::Round($_.PrivateMemorySize64/1MB)) MB"}
"newest detection: $((Get-MpThreatDetection|sort InitialDetectionTime -Desc|select -First 1).InitialDetectionTime)"; Get-Content "$env:LOCALAPPDATA\Meniscus\meniscus.log" -Tail 3; 'alldone' } 2>&1 | Out-String -Width 200 | Out-File $o -Encoding ascii
