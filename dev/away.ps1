# How many seconds nobody has touched the mouse or the keyboard. Look here before a test with real input.
Add-Type 'using System;using System.Runtime.InteropServices;public static class Aw{public struct L{public uint c,t;}[DllImport("user32.dll")]static extern bool GetLastInputInfo(ref L l);public static double S(){var l=new L();l.c=8;GetLastInputInfo(ref l);return (uint)(Environment.TickCount-(int)l.t)/1000.0;}}'
[Aw]::S()
