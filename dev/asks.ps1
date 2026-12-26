# Watches for Windows' question for an administrator and notes what its window is like; clicks nothing. Ends 15 s after
# the first one, or after -Minutes. To target/dev/asks.txt.
param($Minutes=20)
Add-Type @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public class A{delegate bool E(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(E e,IntPtr l);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);[DllImport("user32.dll")]static extern int GetWindowTextLengthW(IntPtr h);[DllImport("user32.dll")]static extern IntPtr GetWindowLongPtrW(IntPtr h,int i);[DllImport("user32.dll")]static extern IntPtr GetWindow(IntPtr h,int i);[DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int a,out int v,int n);
public static List<string> See(){var o=new List<string>();EnumWindows((h,l)=>{var s=new StringBuilder(200);GetClassNameW(h,s,200);uint p;GetWindowThreadProcessId(h,out p);string n="";try{n=System.Diagnostics.Process.GetProcessById((int)p).ProcessName;}catch{}
if(s.ToString().Contains("UAP")||n=="consent"){int c;DwmGetWindowAttribute(h,14,out c,4);o.Add(string.Format("{0} [{1}] visible {2} title {3} ex {4:x} owner {5} cloaked {6}",n,s,IsWindowVisible(h),GetWindowTextLengthW(h),(long)GetWindowLongPtrW(h,-20),GetWindow(h,4),c));}return true;},IntPtr.Zero);return o;}}
'@
$to="$PSScriptRoot\..\target\dev\asks.txt"; "watching" | Out-File $to -Encoding utf8
$end=(Get-Date).AddMinutes($Minutes); $seen=@{}; $first=$true
while((Get-Date) -lt $end){ foreach($s in [A]::See()){ if(!$seen[$s]){ $seen[$s]=1; "$(Get-Date -f HH:mm:ss) $s" | Out-File $to -Append -Encoding utf8; if($first){ $first=$false; $end=(Get-Date).AddSeconds(15) } } }; Start-Sleep -m 250 }
"done" | Out-File $to -Append -Encoding utf8
