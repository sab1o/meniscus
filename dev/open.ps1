# How long our windows take from being asked to being on screen, on the installed Meniscus. Closes only what it opened.
param([string]$Out="$PSScriptRoot\..\target\dev\open.txt")
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;using System.Diagnostics;
public static class Op{
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string n);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr GetProp(IntPtr h,string n);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 public static IntPtr Seen(string c){IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,c,null))!=IntPtr.Zero)if(IsWindowVisible(a))return a;return IntPtr.Zero;}
 public static bool Ready(){IntPtr a=IntPtr.Zero;while((a=FindWindowEx(IntPtr.Zero,a,"meniscus.Files",null))!=IntPtr.Zero)if(GetProp(a,"meniscus.ready")!=IntPtr.Zero)return true;return false;}
 public static string Time(string exe,string args,string cls){if(Seen(cls)!=IntPtr.Zero)return "one is open already";var s=Stopwatch.StartNew();Process.Start(new ProcessStartInfo(exe,args){UseShellExecute=false});IntPtr h;while((h=Seen(cls))==IntPtr.Zero&&s.ElapsedMilliseconds<5000)System.Threading.Thread.Sleep(1);double t=s.Elapsed.TotalMilliseconds;if(h==IntPtr.Zero)return "never came";System.Threading.Thread.Sleep(1200);PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);return t.ToString("0")+" ms";}
}
'@
$exe="$env:USERPROFILE\Meniscus\Meniscus.exe"; $o=@()
foreach($round in 1..2){ foreach($w in @(@('--tasks','meniscus.Tasks'),@('--settings','meniscus.Settings'),@('--note','meniscus.Note'))){
  $ready=$false; if($round -eq 1){ for($i=0;$i -lt 28;$i++){ if([Op]::Ready()){$ready=$true;break}; Start-Sleep -Milliseconds 500 } ; Start-Sleep 1 } else { $ready=[Op]::Ready() }
  $o+=("{0,-18} ready one {1,-5} {2}" -f $w[0],$ready,[Op]::Time($exe,$w[0],$w[1])); Start-Sleep -Milliseconds 700 } }
$o+='alldone'; $o|Out-File $Out -Encoding utf8
