# Types into the path of a Files window on the second screen, by messages: no focus, no real keys.
# Each argument is a line; {D} {U} {T} {E} are Down, Up, Tab and Enter. A picture after each.
param([string[]]$Lines,[string]$At="$env:USERPROFILE\Downloads")
cd $PSScriptRoot\..; . dev\seen.ps1
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Ty{[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);[DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);}
'@
$had=@([S]::All('meniscus.Files')); Start-Process "$env:USERPROFILE\Meniscus\Meniscus.exe" -ArgumentList '--files',"`"$At`"" -WindowStyle Normal
$t=0; do{Start-Sleep -m 60;$h=@([S]::All('meniscus.Files'))|?{$had -notcontains $_}|select -First 1}while(!$h -and $t++ -lt 60)
[void][Ty]::SetWindowPos($h,[IntPtr]0,-1500,120,1100,720,0x14); Start-Sleep -m 700
function Post($m,$w,$l){[void][Ty]::PostMessage($h,$m,[IntPtr]$w,[IntPtr]$l)}
$n=0; foreach($line in $Lines){
  $l=(40 -shl 16) -bor 760; Post 0x200 0 $l; Post 0x201 1 $l; Start-Sleep -m 60; Post 0x202 0 $l; Start-Sleep -m 250; Post 0x102 1 0
  foreach($c in [regex]::Matches($line,'\{.\}|.')){ $v=$c.Value; if($v.Length -eq 3){ Post 0x100 @{D=40;U=38;T=9;E=13}[[string]$v[1]] 0 }else{ Post 0x102 ([int][char]$v) 0 }; Start-Sleep -m 45 }
  Start-Sleep -m 500; Shot "type$n" -1500 120 1100 720; $n++ }
"$h"
