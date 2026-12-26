# Runs a setup of ours over the installed copy, or with -Now has that copy ask GitHub and update itself. Real terminal.
param([string]$Setup,[switch]$Now,[string]$Out="$PSScriptRoot\..\target\dev\taken.txt")
Set-Content $Out $null; $exe="$env:USERPROFILE\Meniscus\Meniscus.exe"
function Tell($w){ $v=(Get-Item $exe).VersionInfo.FileVersion; $h=(Get-FileHash $exe).Hash.Substring(0,12); "$w version $v, $h, running: $(@(Get-Process Meniscus -EA 0|?{$_.Path -eq $exe}).Count)"|Add-Content $Out }
Tell 'before'; $t=[Diagnostics.Stopwatch]::StartNew()
if($Now){ $p=Start-Process $exe '--update-check','--by-hand' -PassThru -Wait; "asked: $($p.ExitCode) (10: there is a newer one) after $($t.ElapsedMilliseconds) ms"|Add-Content $Out
  $p=Start-Process $exe '--update-now','--by-hand' -PassThru; $null=$p.Handle; $p.WaitForExit(90000)|Out-Null; "taken: $($p.ExitCode)"|Add-Content $Out }
else{ $p=Start-Process $Setup '--update','--by-hand' -PassThru; $null=$p.Handle; $p.WaitForExit(90000)|Out-Null; "setup: $($p.ExitCode)"|Add-Content $Out }
while(-not(Get-Process Meniscus -EA 0|?{$_.Path -eq $exe}) -and $t.Elapsed.TotalSeconds -lt 100){Start-Sleep -m 200}
"over after $($t.Elapsed.TotalSeconds.ToString('0.0')) s"|Add-Content $Out; Start-Sleep 6; Tell 'after'
"newest detection: $((Get-MpThreatDetection|sort InitialDetectionTime -Desc|select -First 1).InitialDetectionTime)"|Add-Content $Out; 'alldone'|Add-Content $Out
