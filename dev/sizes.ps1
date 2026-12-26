# Whether windows end where the dock begins at each of its sizes: our Notepad maximized, and Files put to the
# side. The size that was set is put back. Real terminal.
$o="$PSScriptRoot\..\target\dev\sizes.txt"; Set-Content $o $null; . "$PSScriptRoot\seen.ps1"
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Z{public struct R{public int l,t,r,b;}
[DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int n);[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);
[DllImport("user32.dll")]public static extern bool SystemParametersInfo(uint a,uint b,ref R r,uint c);[DllImport("dwmapi.dll")]public static extern int DwmGetWindowAttribute(IntPtr h,int a,ref R r,int s);
[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,ref R r);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern uint RegisterWindowMessage(string s);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
public static int Bottom(IntPtr h){var r=new R();DwmGetWindowAttribute(h,9,ref r,16);return r.b;}public static int Work(){var r=new R();SystemParametersInfo(0x30,0,ref r,0);return r.b;}}
'@
$conf="$env:LOCALAPPDATA\Meniscus\meniscus.json"; $before=[IO.File]::ReadAllText($conf); $told=[Z]::RegisterWindowMessage('meniscus.changed')
function Size($n){ [IO.File]::WriteAllText($conf,($before -replace '"dock_size":\s*\d',"`"dock_size`": $n")); [void][Z]::PostMessage([IntPtr]0xffff,$told,0,0); Start-Sleep -m 1500 }
$had=@([S]::All("meniscus.Note"))+@([S]::All("meniscus.Files")); $f="$env:TEMP\meniscus-size"; Set-Content "$f.txt" 1
Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" -ArgumentList "--note","$f.txt"; Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" -ArgumentList "--files","C:\Windows"; Start-Sleep 3
$mine=@([S]::All("meniscus.Note")|?{$had -notcontains $_})+@([S]::All("meniscus.Files")|?{$had -notcontains $_ -and [S]::IsWindowVisible($_)})
& { "windows: $($mine.Count)"
try{ [void][Z]::ShowWindow($mine[0],3); $w=[Z]::Work(); $r=New-Object Z+R; [void][Z]::GetWindowRect($mine[1],[ref]$r); $edge=$r.b-[Z]::Bottom($mine[1]); [void][Z]::SetWindowPos($mine[1],0,0,0,900,$w+$edge,0x14); Start-Sleep -m 500
foreach($n in 1,2,0,2,1){ Size $n; "size ${n}: work area $([Z]::Work()), maximized $([Z]::Bottom($mine[0])), at the side $([Z]::Bottom($mine[1]))" } }
finally{ [IO.File]::WriteAllText($conf,$before); [void][Z]::PostMessage([IntPtr]0xffff,$told,0,0); foreach($h in $mine){[void][Z]::PostMessage($h,0x10,0,0)} ; Remove-Item "$f.txt" }
Start-Sleep 1; "put back, work area $([Z]::Work())"; 'done' } *>&1 | Out-String | Out-File $o -Encoding ascii
