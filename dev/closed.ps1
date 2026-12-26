# Whether the dock forgets a window that stood behind it once that closes. Real terminal; waits until nobody uses the PC.
$t="$PSScriptRoot\..\target\dev"; Remove-Item "$t\closed.txt" -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type -AssemblyName System.Windows.Forms
$until=(Get-Date).AddMinutes(4); while(!(Alone)){ if((Get-Date) -gt $until){ Set-Content "$t\closed.txt" 'in use'; return }; Start-Sleep 1 }
$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
$f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=(New-Object Drawing.Rectangle ($s.Left+200),($s.Bottom-600),1000,600);BackColor='Red'}
$f.TopMost=$true; $f.Show(); $f.TopMost=$false; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 500
Click ($s.Left+400) ($s.Bottom-400); Mark; [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 1200; [Windows.Forms.Application]::DoEvents()
$front=[S]::GetForegroundWindow() -eq $f.Handle; Shot 'closed-0' ($s.Left+780) ($s.Bottom-80) 1140 80
$f.Close(); [Windows.Forms.Application]::DoEvents(); Start-Sleep 2; Shot 'closed-1' ($s.Left+780) ($s.Bottom-80) 1140 80
Set-Content "$t\closed.txt" "it was in front: $front"
