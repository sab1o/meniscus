# What a measurement ran on, for dev/benchmark.ps1. Only what is told here is written down: no name of the PC or of its
# user, no path, no serial number, no number of a device.
param([Parameter(Mandatory)][string]$Exe, [string]$OtherDrive = '', [string]$AppIs = '')
$ErrorActionPreference = 'Stop'
function Try-To($What) { try { & $What } catch { $null } }
Add-Type @'
using System;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class Bs{
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]struct D{[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string name;public ushort spec,driver,size,extra;public uint fields;public int x,y;public uint turned,fixedOut;public short color,duplex,yres,tt,collate;[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string form;public ushort logpixels;public uint bits,w,h,flags,hz,a,b,c,d,e,f,g,i;}
 [StructLayout(LayoutKind.Sequential)]struct R{public int l,t,r,b;}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]struct M{public int cb;public R all,work;public uint flags;[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string device;}
 delegate bool P(IntPtr m,IntPtr dc,ref R r,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumDisplayMonitors(IntPtr dc,IntPtr clip,P p,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern bool GetMonitorInfo(IntPtr m,ref M i);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern bool EnumDisplaySettings(string device,int n,ref D d);
 [DllImport("shcore.dll")]static extern int GetDpiForMonitor(IntPtr m,int kind,out uint x,out uint y);
 [DllImport("user32.dll")]static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")]static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
 // Width, height, refreshes a second, scaling in percent, 1 for the main one.
 public static List<int[]> Screens(){SetThreadDpiAwarenessContext((IntPtr)(-4));var o=new List<int[]>();
  EnumDisplayMonitors(IntPtr.Zero,IntPtr.Zero,delegate(IntPtr m,IntPtr dc,ref R r,IntPtr l){var i=new M();i.cb=Marshal.SizeOf(typeof(M));GetMonitorInfo(m,ref i);var d=new D();d.size=(ushort)Marshal.SizeOf(typeof(D));EnumDisplaySettings(i.device,-1,ref d);uint x=96,y;GetDpiForMonitor(m,0,out x,out y);o.Add(new[]{(int)d.w,(int)d.h,(int)d.hz,(int)(x*100/96),(int)(i.flags&1)});return true;},IntPtr.Zero);return o;}
}
'@
function Get-Drive([string]$Letter) {
    $v = Get-Volume -DriveLetter $Letter; $d = Get-Partition -DriveLetter $Letter | Get-Disk
    $kind = Try-To { [string](Get-PhysicalDisk | Where-Object DeviceId -eq $d.Number).MediaType }
    [ordered]@{ model = "$($d.FriendlyName)".Trim(); interface = "$($d.BusType)"; kind = $kind; file_system = "$($v.FileSystemType)"; cluster_bytes = $v.AllocationUnitSize; size_gb = [math]::Round($v.Size / 1GB); free_gb = [math]::Round($v.SizeRemaining / 1GB) }
}
$cpu = @(Get-CimInstance Win32_Processor)
$ram = @(Get-CimInstance Win32_PhysicalMemory)
$cards = @(Get-CimInstance Win32_VideoController | Where-Object { $_.PNPDeviceID -like 'PCI*' })
$win = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
# A plan that somebody made has a name of its own, which is not told.
$plans = @{ '381b4222-f694-41f0-9685-ff5bb260df2e' = 'Balanced'; '8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c' = 'High performance'; 'a1841308-3541-4fab-bc81-f71556f20b4a' = 'Power saver'; 'e9a42b02-d5df-448d-aa00-03f14749eb61' = 'Ultimate performance' }
$modes = @{ '00000000-0000-0000-0000-000000000000' = 'Balanced'; '961cc777-2547-4f9d-8174-7d86181b8a7a' = 'Best power efficiency'; 'ded574b5-45a0-4f42-8737-46345c09c238' = 'Best performance' }
$plan = if ("$(powercfg.exe /getactivescheme)" -match '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}') { if ($plans[$Matches[0]]) { $plans[$Matches[0]] } else { 'one of its own' } }
$mode = Try-To { $modes["$((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes').ActiveOverlayAcPowerScheme)"] }
Add-Type -AssemblyName System.Windows.Forms
$guard = Try-To { Get-MpComputerStatus }
$exeInfo = if (Test-Path $Exe) { Get-Item $Exe }
$root = Split-Path $PSScriptRoot
function Ask-Git { $ErrorActionPreference = 'Continue'; (& git -C $root @args 2>$null) -join "`n" }
[ordered]@{
    when_utc = [DateTime]::UtcNow.ToString('yyyy-MM-dd HH:mm')
    processor = [ordered]@{ name = "$($cpu[0].Name)".Trim(); cores = ($cpu | Measure-Object NumberOfCores -Sum).Sum; threads = ($cpu | Measure-Object NumberOfLogicalProcessors -Sum).Sum }
    memory = [ordered]@{ gb = [math]::Round(($ram | Measure-Object Capacity -Sum).Sum / 1GB); modules = $ram.Count; mt_per_second = ($ram | Select-Object -First 1).ConfiguredClockSpeed }
    graphics = @($cards | ForEach-Object { [ordered]@{ name = $_.Name; driver = $_.DriverVersion } })
    screens = @([Bs]::Screens() | ForEach-Object { [ordered]@{ size = "$($_[0]) x $($_[1])"; hz = $_[2]; scaling_percent = $_[3]; main = $_[4] -eq 1 } })
    drive = Try-To { Get-Drive $env:TEMP[0] }
    other_drive = if ($OtherDrive) { Try-To { Get-Drive $OtherDrive[0] } } else { $null }
    windows = [ordered]@{ edition = $win.EditionID; version = $win.DisplayVersion; build = "$($win.CurrentBuild).$($win.UBR)" }
    power = [ordered]@{ plan = $plan; mode = $mode; source = [string][Windows.Forms.SystemInformation]::PowerStatus.PowerLineStatus }
    defender = [ordered]@{
        real_time_protection = if ($guard) { $guard.RealTimeProtectionEnabled } else { $null }
        engine = if ($guard) { $guard.AMEngineVersion } else { $null }
        # Its exclusions can only be read by an administrator.
        exclusions = 'not read'
        others = @(Try-To { Get-CimInstance -Namespace root/SecurityCenter2 AntiVirusProduct | Where-Object displayName -notlike '*Defender*' | ForEach-Object displayName })
    }
    tools = [ordered]@{
        rust = "$(rustc -V)"; gcc = "$(Try-To { gcc -dumpfullversion })"; node = "$(Try-To { node -v })"; powershell = "$($PSVersionTable.PSVersion)"
        robocopy = (Get-Item "$env:SystemRoot\System32\robocopy.exe").VersionInfo.ProductVersion; tar = "$(& "$env:SystemRoot\System32\tar.exe" --version)"
    }
    meniscus = [ordered]@{
        source_version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"), '(?m)^version = "([^"]+)"').Groups[1].Value
        source_commit = Ask-Git rev-parse HEAD
        source_changed = [bool](Ask-Git status --porcelain --untracked-files=no)
        # Copying, ZIP and search are measured in the project's own test program, built as a release is built.
        test_build = 'shipping profile: opt-level 3, fat LTO, one codegen unit'
        # Windows, memory and frames are measured on what is installed. What that is, only who installed it can say.
        installed = if ($exeInfo) { [ordered]@{ is = $(if ($AppIs) { $AppIs } else { 'not told' }); version = $exeInfo.VersionInfo.ProductVersion; bytes = $exeInfo.Length; sha256 = (Get-FileHash $Exe).Hash.ToLower() } } else { $null }
    }
}
