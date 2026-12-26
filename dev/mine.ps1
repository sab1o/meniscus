# Whether nobody but these tests has touched the PC: the last input is a minute old, or is the last one a test itself made.
Add-Type 'using System;using System.Runtime.InteropServices;public static class Mi{public struct L{public uint c,t;}[DllImport("user32.dll")]static extern bool GetLastInputInfo(ref L l);public static uint T(){var l=new L();l.c=8;GetLastInputInfo(ref l);return l.t;}}'
$mark="$PSScriptRoot\..\target\dev\mine.txt"
function Alone{ $t=[Mi]::T(); if(((Get-Content $mark -EA 0)|select -First 1) -eq "$t"){return $true}; ([uint32][Environment]::TickCount-$t)/1000 -ge 60 }
function Mark{ Start-Sleep -m 150; [Mi]::T()|Set-Content $mark }
