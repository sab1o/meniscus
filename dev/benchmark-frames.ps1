# How soon a panel of the dock answers a key and how long its frames take, for dev/benchmark.ps1. What the figures mean
# stands in benchmarks/methodology/frames.md. It presses real keys, so it waits until nobody has used the PC for a minute
# and stops once somebody does (dev/mine.ps1). Meniscus is ended and started again, twice: the first time so that it
# writes down each frame, the second time as it was.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Exe, [int]$Trials = 10, [int]$Minutes = 20)
$ErrorActionPreference = 'Stop'
$null = New-Item -ItemType Directory -Force "$PSScriptRoot\..\target\dev"
. "$PSScriptRoot\benchmark-common.ps1"; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
Add-Type 'using System.IO;using System.Diagnostics;public static class Fg{
 // Until something is written behind this place of the file: the milliseconds, or -1.
 public static double Until(FileStream f,long from,Stopwatch t,int ms){while(t.ElapsedMilliseconds<ms){if(f.Length>from)return t.Elapsed.TotalMilliseconds;}return -1;}}'
$log = Join-Path $env:TEMP "meniscus-frames-$PID.txt"
$until = (Get-Date).AddMinutes($Minutes)
while (-not (Alone)) { if ((Get-Date) -gt $until) { throw 'Somebody used the PC all the time: no frames were measured.' }; Start-Sleep 1 }
# Win, Win+A, Win+X, and three letters into the search of the launcher. Nothing of the user's is opened, chosen or sent.
$panels = [ordered]@{
    'launcher'         = @{ open = { Tap 0x5B 20 }; key = $null }
    'control center'   = @{ open = { Chord 0x5B 0x41 }; key = $null }
    'menu of tools'    = @{ open = { Chord 0x5B 0x58 }; key = $null }
    'typing to search' = @{ open = { Tap 0x5B 20 }; key = 0x53, 0x45, 0x54 }
}
$f = $null
try {
    Stop-Shell $Exe
    $env:MENISCUS_TIMES = $log
    try { Start-Shell $Exe } finally { Remove-Item env:MENISCUS_TIMES }
    Start-Sleep 25
    $f = New-Object IO.FileStream $log, 'Open', 'Read', 'ReadWrite, Delete'
    $read = New-Object IO.StreamReader $f
    :all foreach ($round in 0..$Trials) {
        foreach ($name in $panels.Keys) {
            if (-not (Alone)) { Write-Line $Out ([ordered]@{ kind = 'stopped'; bench = 'frames'; why = 'somebody used the PC' }); break all }
            $p = $panels[$name]
            $from = $f.Length; $t = [Diagnostics.Stopwatch]::StartNew()
            if ($p.key) { & $p.open; Mark; Start-Sleep -Milliseconds 900; $from = $f.Length; $t.Restart(); foreach ($k in $p.key) { Tap $k 15; Start-Sleep -Milliseconds 90 } } else { & $p.open }
            $first = [Fg]::Until($f, $from, $t, 3000)
            Mark; Start-Sleep -Milliseconds 900
            $null = $f.Seek($from, 'Begin'); $read.DiscardBufferedData()
            # Of each frame: the time since the one before, and how long making and showing it took.
            $frames = @(foreach ($l in $read.ReadToEnd() -split "`n") { if ($l -match '^(\d+) dock dt (\S+) \S+ \S+ (\S+)') { , @([double]$Matches[2], [double]$Matches[3]) } })
            Write-Line $Out ([ordered]@{ kind = 'run'; bench = 'frames'; workload = $name; way = 'meniscus'; round = $round + 1; first = $round -eq 0; warmup = $false; ok = $first -ge 0 -and $frames.Count -gt 0
                    ms = $(if ($p.key -or $first -lt 0) { $null } else { [math]::Round($first, 2) }); frames = $frames.Count; apart_ms = @($frames | ForEach-Object { $_[0] }); took_ms = @($frames | ForEach-Object { $_[1] }) })
            Write-Host "  $name, round $($round + 1): first frame after $([math]::Round($first)) ms, $($frames.Count) frames"
            foreach ($i in 1..2) { if (Alone) { Tap 0x1B 15; Mark; Start-Sleep -Milliseconds 400 } }
            Start-Sleep -Milliseconds 900
        }
    }
}
finally {
    if ($f) { $f.Dispose() }
    try { Stop-Shell $Exe } catch { Write-Warning $_ }
    if (-not [Bm]::Count('meniscus.Dock')) { Start-Shell $Exe }
    if (Test-Path $log) { Remove-Item $log }
}
