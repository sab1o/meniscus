# The dock of the second screen with the pointer on an app, by messages. Needs install -Times.
cd $PSScriptRoot\..; . dev\seen.ps1
$h=[S]::All('meniscus.Dock')|?{$r=New-Object S+R;[void][S]::GetWindowRect($_,[ref]$r);$r.l -lt 0}|select -First 1
foreach($x in 880,925,970){[void][S]::PostMessage($h,0x200,[IntPtr]0,[IntPtr]((1042 -shl 16) -bor $x));Start-Sleep -m 60}
foreach($i in 0..5){Start-Sleep -m 120; Shot "hover$i" -1300 860 760 220}; [void][S]::PostMessage($h,0x2A3,[IntPtr]0,[IntPtr]0)
