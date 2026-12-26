# A Files window of the last build on the second screen, led by messages: no real keys or mouse.
# Steps: a click `c:x,y`, twice `d:x,y`, right `r:x,y`, middle `m:x,y`, a move `h:x,y`, a key `k:46`, letters `t:abc`, a wait `w:300`, a picture `s:name`.
param([string]$At,[string[]]$Do,[string]$Exe='target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe',[string]$Class='meniscus.Files',[string]$Arg='--files',[switch]$Keep)
if($Do.Count -eq 1){$Do=$Do[0] -split ';'}
. "$PSScriptRoot\seen.ps1"; if(![IO.Path]::IsPathRooted($Exe)){$Exe="$PSScriptRoot\..\$Exe"}
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class Fi{[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);}
'@
$had=@([S]::All($Class)); $p=Start-Process (Resolve-Path $Exe) -ArgumentList $Arg,"`"$At`"" -PassThru
$t=0; do{Start-Sleep -m 40;$h=@([S]::All($Class))|?{$had -notcontains $_}|select -First 1}while(!$h -and $t++ -lt 90)
Start-Sleep -m 500; [void][Fi]::SetWindowPos($h,[IntPtr](-1),-1500,120,1100,720,0x10); Start-Sleep -m 600
function Post($m,$w,$l){[void][S]::PostMessage($h,$m,[IntPtr]$w,[IntPtr]$l)}
foreach($s in $Do){ $k,$v=$s -split ':',2; if('cdrmh'.Contains($k)){$x,$y=$v -split ',';$l=([int]$y -shl 16) -bor [int]$x; Post 0x200 0 $l; Start-Sleep -m 40}
  switch($k){ c{Post 0x201 1 $l;Start-Sleep -m 40;Post 0x202 0 $l} d{foreach($i in 0,1){Post 0x201 1 $l;Start-Sleep -m 30;Post 0x202 0 $l;Start-Sleep -m 50}} r{Post 0x204 2 $l;Post 0x205 0 $l} m{Post 0x207 16 $l;Post 0x208 0 $l}
    k{Post 0x100 ([int]$v) 0} t{foreach($c in $v.ToCharArray()){Post 0x102 ([int]$c) 0;Start-Sleep -m 15}} w{Start-Sleep -m ([int]$v)} s{Shot $v -1500 120 1100 720} }
  Start-Sleep -m 60 }
if(!$Keep){Post 0x10 0 0}
