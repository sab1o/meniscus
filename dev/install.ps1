# Puts the last build in C:\Users\<you>\Meniscus, starts it, and has it start at sign-in.
#   & .\dev\install.ps1            installs or updates
#   & .\dev\install.ps1 -Remove    ends it, takes the shortcuts and the copy away; Windows' own bar comes back
# It runs on top of the shell that is there and changes no Winlogon setting.
param([switch]$Remove, [switch]$Times)  # -Times: writes how long each frame takes to target\dev\times.txt
$ErrorActionPreference = 'Stop'
$resumePrevious = $false
$root = Split-Path $PSScriptRoot
$to = Join-Path $env:USERPROFILE 'Meniscus'
$exe = Join-Path $to 'Meniscus.exe'
$link = Join-Path ([Environment]::GetFolderPath('Startup')) 'Meniscus.lnk'
$start = Join-Path ([Environment]::GetFolderPath('Programs')) 'Meniscus.lnk'  # its entry in the Start menu
$dll = Join-Path $to 'meniscus_dialog.dll'
$built = Join-Path $root 'target\quick\x86_64-pc-windows-gnu\release'

# The library other programs load stays in them until they end: in use, it can be renamed but not deleted.
function Remove-Library {
    Remove-Item "$dll.old-*" -Force -ErrorAction SilentlyContinue
    if (-not (Test-Path $dll)) { return }
    try { Remove-Item $dll -Force }
    catch {
        $n = 1; while (Test-Path "$dll.old-$n") { $n++ }
        Rename-Item $dll "meniscus_dialog.dll.old-$n"
    }
}

# Built here, and before anything is closed: the program's own build leaves it out.
if (-not $Remove) {
    $env:CARGO_PROFILE_RELEASE_LTO = 'off'; $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16'
    $env:CARGO_PROFILE_RELEASE_INCREMENTAL = 'true'; $env:CARGO_PROFILE_RELEASE_OPT_LEVEL = '2'
    cargo build --manifest-path "$root\Cargo.toml" --target-dir "$root\target\quick" --locked --release --target x86_64-pc-windows-gnu -p dialog
    if ($LASTEXITCODE) { throw 'The library for Open and Save windows did not build.' }
    . "$PSScriptRoot\verify-build.ps1"
    $checked = Test-MeniscusBuild $built
}

Add-Type @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class MeniscusWindows{
 delegate bool P(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);
 [DllImport("user32.dll")]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static void Close(){foreach(var c in new[]{"meniscus.Note","meniscus.View","meniscus.Play","meniscus.Tasks","meniscus.Files","meniscus.Settings","meniscus.Pick","meniscus.Dock"})EnumWindows((h,l)=>{var s=new StringBuilder(64);GetClassName(h,s,64);if(s.ToString()==c)PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);return true;},IntPtr.Zero);}
}
'@
# Only resume an existing installation if closing it failed before any replacement.
# In particular a failed preflight or a partially copied update must never start it.
trap {
    if ($resumePrevious -and (Test-Path $exe) -and -not (Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'" | Where-Object CommandLine -like '*--stay*')) { Start-Process $exe -ArgumentList '--stay' -WorkingDirectory $to }
    break
}
# Closed by message, it gives the taskbar and the work area back.
$ours = @(Get-Process Meniscus -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -or $_.Path -like "$built\*" })
if ($ours) {
    $resumePrevious = -not $Remove -and ($exe -in $ours.Path)
    [MeniscusWindows]::Close()
    $ours | Wait-Process -Timeout 20
    $resumePrevious = $false
}
if ($Remove) {
    # Folders, archives and text go back to the programs they had, Open and Save windows to Windows.
    if (Test-Path $exe) { Start-Process $exe -ArgumentList '--start-with-windows', 'off' -Wait; Start-Process $exe -ArgumentList "--give-back" -Wait }
    # A quarantine can leave the DLL registered even when there is no app to ask.
    . "$PSScriptRoot\detach-dialogs.ps1"
    Remove-MeniscusDialogRegistration $dll
    foreach ($f in $link, $start, $exe) { if (Test-Path $f) { Remove-Item $f } }
    Remove-Library
    # What it can make again by itself.
    foreach ($f in "names", "first") { $f = "$env:LOCALAPPDATA\Meniscus\$f"; if (Test-Path $f) { Remove-Item $f -Recurse } }
    'Meniscus is gone from this PC. Your settings and files were left alone.'
    return
}
$null = New-Item -ItemType Directory -Force $to
# The file may be held for a moment after the program ended.
for ($try = 1; ; $try++) {
    try { Copy-Item "$built\Meniscus.exe" $exe -Force; break }
    catch { if ($try -ge 20) { throw }; Start-Sleep -Milliseconds 500 }
}
Remove-Library
Copy-Item "$built\meniscus_dialog.dll" $dll
Assert-MeniscusCopy $exe $checked['Meniscus.exe']
Assert-MeniscusCopy $dll $checked['meniscus_dialog.dll']
if (Test-Path "$root\licenses") {
$null = New-Item -ItemType Directory -Force "$to\licenses"
Copy-Item "$root\licenses\*" "$to\licenses" -Force
}
# A task that starts it the moment the user signs in; the Startup folder where Windows refuses one.
Start-Process $exe -ArgumentList '--start-with-windows', 'on' -Wait
if ($Times) { $env:MENISCUS_TIMES = "$root\target\dev\times.txt" }
Start-Process $exe -ArgumentList '--stay' -WorkingDirectory $to
# An entry in the Start menu, to start it again after it was ended.
$entry = (New-Object -ComObject WScript.Shell).CreateShortcut($start)
$entry.TargetPath = $exe; $entry.Arguments = '--stay'; $entry.WorkingDirectory = $to; $entry.Description = 'Meniscus desktop'
$entry.Save()
"Installed: $exe"
"Starts at sign-in: $([bool](Get-ScheduledTask Meniscus -ErrorAction SilentlyContinue)) (task), $(Test-Path $link) (Startup folder)"
