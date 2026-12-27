# What the parts of dev/benchmark.ps1 share. Dot-source it.
$utf = New-Object Text.UTF8Encoding $false
# One line of JSON. Written at once, so that what was measured is there also when something later goes wrong.
function Write-Line([string]$File, $What) { [IO.File]::AppendAllText($File, (ConvertTo-Json $What -Compress -Depth 6) + "`n", $utf) }

Add-Type @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class Bm{
 [StructLayout(LayoutKind.Sequential)]struct L{public uint c,t;}
 [DllImport("user32.dll")]static extern bool GetLastInputInfo(ref L l);
 // When somebody touched the mouse or the keyboard last. It has to be the same before and after a run.
 public static uint Input(){var l=new L();l.c=8;GetLastInputInfo(ref l);return l.t;}
 // Keeps the PC and its screen awake for as long as this PowerShell runs. No setting is changed.
 [DllImport("kernel32.dll")]static extern uint SetThreadExecutionState(uint s);
 public static void Awake(bool on){SetThreadExecutionState(on?0x80000003u:0x80000000u);}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr GetProp(IntPtr h,string n);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 static List<IntPtr> All(string c){var s=new List<IntPtr>();var a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,c,null))!=IntPtr.Zero)s.Add(a);return s;}
 // The process whose window of files waits to be asked for: what it was started with does not tell it from one in use.
 public static uint Waits(){foreach(var h in All("meniscus.Files"))if(GetProp(h,"meniscus.ready")!=IntPtr.Zero){uint p;GetWindowThreadProcessId(h,out p);return p;}return 0;}
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 // The windows of files that are open. All of them are in one process.
 public static List<IntPtr> Open(){return All("meniscus.Files").FindAll(h=>IsWindowVisible(h));}
 public static void Shut(IntPtr h){PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);}
 public static int Count(string c){return All(c).Count;}
 public static void Close(string c){foreach(var h in All(c))PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);}
 [StructLayout(LayoutKind.Sequential)]struct M{public uint cb,faults;public UIntPtr peakws,ws,qpp,qp,qpn,qn,pagefile,peakpf,priv,own;public ulong shared;}
 [DllImport("psapi.dll")]static extern bool GetProcessMemoryInfo(IntPtr h,ref M m,uint n);
 // Bytes: the private working set (Task Manager's "Memory") and the private commit. Windows 11 22H2 or newer.
 public static long[] Holds(IntPtr h){var m=new M();m.cb=(uint)Marshal.SizeOf(typeof(M));if(!GetProcessMemoryInfo(h,ref m,m.cb))return null;return new[]{(long)m.own.ToUInt64(),(long)m.priv.ToUInt64()};}
}
'@

# Every Meniscus.exe that runs, and which part it is. The desktop is drawn by the process of the dock.
$names = @{ stay = 'watchdog'; dock = 'dock and desktop'; replay = 'replay'; index = 'index writer'; settings = 'settings'; tasks = 'task manager'; view = 'viewer'; play = 'player'; note = 'notepad'; files = 'files, open'; select = 'files, open'; rename = 'files, open' }
function Get-Parts {
    $waits = [Bm]::Waits()
    foreach ($p in Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'") {
        $part = if ($p.ProcessId -eq $waits) { 'files, waiting' } elseif ($p.CommandLine -match ('\s--(' + ($names.Keys -join '|') + ')\b')) { $names[$Matches[1]] } else { 'other' }
        [pscustomobject]@{ Id = [int]$p.ProcessId; Part = $part }
    }
}

# Ends the shell the way dev/install.ps1 does, by a message: it gives the taskbar and the work area back. Not while a
# window of Meniscus is open: it would be closed with it.
function Stop-Shell([string]$Exe) {
    $open = @(Get-Parts | Where-Object Part -notin 'watchdog', 'dock and desktop', 'files, waiting', 'replay', 'index writer')
    if ($open) { throw "Close the windows of Meniscus first: $(@($open.Part | Sort-Object -Unique) -join ', ')." }
    $ours = @(Get-Process Meniscus -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe })
    foreach ($c in 'meniscus.Files', 'meniscus.Dock') { [Bm]::Close($c) }
    if ($ours) { $ours | Wait-Process -Timeout 25 }
}
function Start-Shell([string]$Exe) { Start-Process $Exe -ArgumentList '--stay' -WorkingDirectory (Split-Path $Exe) }
