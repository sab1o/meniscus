# The foot of the second screen as it is now.
cd $PSScriptRoot\..; . dev\seen.ps1; Shot 'foot' -1920 960 1920 120
foreach($c in 'meniscus.Dock','meniscus.Glass'){foreach($h in [S]::All($c)){$r=New-Object S+R;[void][S]::GetWindowRect($h,[ref]$r);"$c $($r.l),$($r.t),$($r.r),$($r.b) visible=$([S]::IsWindowVisible($h))"}}
