# What Instant Replay costs while the screen changes all the time: each engine of the graphics card, the processor and the
# memory. A dot of 4 points of our own blinks in the corner so that there is a new picture at every refresh.
param([int]$Seconds=12,[string]$Set='"replay_seconds":30',[switch]$Trim,[string]$Exe="$PSScriptRoot\..\target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe")
$data="$PSScriptRoot\..\target\dev\replaydata"; New-Item -ItemType Directory -Force "$data\Meniscus" | Out-Null; $data=(Resolve-Path $data).Path
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing @'
using System;using System.Threading;using System.Windows.Forms;using System.Runtime.InteropServices;
public class Dot:Form{public static volatile bool On=true;[DllImport("user32.dll")]static extern bool SetLayeredWindowAttributes(IntPtr h,uint k,byte a,uint f);
[DllImport("dwmapi.dll")]static extern int DwmFlush();[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowW(string c,string t);
[DllImport("psapi.dll")]public static extern bool EmptyWorkingSet(IntPtr p);[DllImport("user32.dll")]public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
[StructLayout(LayoutKind.Sequential)]public struct M{public uint cb,faults;public UIntPtr peak,ws,a,b,c,d,page,peakpage,priv,privws,commit;}
[DllImport("kernel32.dll")]static extern bool K32GetProcessMemoryInfo(IntPtr p,out M m,uint cb);
public static string Mem(IntPtr p){M m;K32GetProcessMemoryInfo(p,out m,(uint)Marshal.SizeOf(typeof(M)));return string.Format("task manager {0:0.0} MB, working set {1:0.0}, private {2:0.0}",(ulong)m.privws/1048576.0,(ulong)m.ws/1048576.0,(ulong)m.priv/1048576.0);}
protected override CreateParams CreateParams{get{var c=base.CreateParams;c.ExStyle|=0x080800A8;return c;}}protected override bool ShowWithoutActivation{get{return true;}}
public static void Go(){var t=new Thread(()=>{var f=new Dot{FormBorderStyle=FormBorderStyle.None,StartPosition=FormStartPosition.Manual,Left=0,Top=0,MinimumSize=new System.Drawing.Size(1,1),ShowInTaskbar=false,TopMost=true};f.Show();f.SetBounds(0,0,4,4);byte a=60;while(On){a=(byte)(a==60?90:60);SetLayeredWindowAttributes(f.Handle,0,a,2);Application.DoEvents();DwmFlush();}f.Close();});t.SetApartmentState(ApartmentState.STA);t.IsBackground=true;t.Start();}}
'@
if([Dot]::FindWindowW('meniscus.Replay',$null) -ne [IntPtr]::Zero){ 'one runs already: not touched'; return }
"{`"replay`":true,$Set}" | Set-Content "$data\Meniscus\meniscus.json" -Encoding ascii
$was=$env:LOCALAPPDATA; $env:LOCALAPPDATA=$data; $p=Start-Process $Exe '--replay' -PassThru; $env:LOCALAPPDATA=$was; $null=$p.Handle
[Dot]::Go(); Start-Sleep 4; "4 s: $([Dot]::Mem($p.Handle))"
if($Trim){ [void][Dot]::EmptyWorkingSet($p.Handle); Start-Sleep 3; "3 s after a trim: $([Dot]::Mem($p.Handle))" }
$p.Refresh(); $a=$p.TotalProcessorTime.TotalMilliseconds; $w=[Diagnostics.Stopwatch]::StartNew()
$all=(Get-Counter '\GPU Engine(*)\Utilization Percentage','\GPU Process Memory(*)\Dedicated Usage' -SampleInterval 1 -MaxSamples $Seconds -EA 0).CounterSamples | ? InstanceName -like "pid_$($p.Id)_*"
$p.Refresh(); "processor $([math]::Round(($p.TotalProcessorTime.TotalMilliseconds-$a)/$w.ElapsedMilliseconds*100/[Environment]::ProcessorCount,2)) %"
$all | ? Path -like '*utilization*' | group { $_.InstanceName -replace '^.*engtype_','' } | % { $n=@($_.Group | group InstanceName).Count; $m=$_.Group | measure CookedValue -Average -Maximum; "gpu $($_.Name): $([math]::Round($m.Average*$n,2)) % (one at most $([math]::Round($m.Maximum,1)))" }
"memory of the card $([math]::Round(($all | ? Path -like '*dedicated*' | measure CookedValue -Maximum).Maximum/1MB)) MB"
"end: $([Dot]::Mem($p.Handle))"
[void][Dot]::PostMessageW([Dot]::FindWindowW('meniscus.Replay',$null),0x10,[IntPtr]::Zero,[IntPtr]::Zero); [Dot]::On=$false; if(!$p.WaitForExit(5000)){ Stop-Process $p.Id }
