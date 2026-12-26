# What each process of the installed Meniscus holds and uses, for dev/benchmark.ps1. What the figures mean stands in
# benchmarks/methodology/memory.md. Never call SetProcessWorkingSetSize or EmptyWorkingSet here: what is told is what is there.
#   -Restart   ends Meniscus and starts it again, to look from its first seconds on; and what Windows' own compositor holds without it
#   -Replay    also a process of Instant Replay, with settings of its own in a temporary folder. It keeps the screen in memory; no film is written.
#   -Soak      so many minutes of doing nothing at the end, looked at every five
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Exe, [switch]$Restart, [switch]$Replay, [int]$Soak = 0, [int]$Seconds = 10, [int]$Looks = 5)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\benchmark-common.ps1"
$cores = [Environment]::ProcessorCount

# The counters of the graphics card. Null where this Windows calls them otherwise: then nothing is told, instead of 0.
function Get-Card([string[]]$Counters, [int]$For) {
    try { if ($For) { (Get-Counter $Counters -SampleInterval $For -MaxSamples 1 -ErrorAction Stop).CounterSamples } else { (Get-Counter $Counters -ErrorAction Stop).CounterSamples } } catch { $null }
}
function Add-Up($Samples, [int]$Id, [string]$Path) { if ($null -eq $Samples) { return $null }; [double](($Samples | Where-Object { $_.InstanceName -like "pid_${Id}_*" -and $_.Path -like $Path } | Measure-Object CookedValue -Sum).Sum) }

# Looks at all parts, and at Windows' compositor, over some seconds.
function Look([string]$Phase, [int]$Number, $Only) {
    $parts = if ($Only) { @($Only) } else { @(Get-Parts) }
    $held = @{}; foreach ($p in $parts) { $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue; if ($q) { $null = $q.Handle; $held[$p.Id] = $q, $q.TotalProcessorTime.TotalMilliseconds } }
    $dwm = @(Get-Process dwm -ErrorAction SilentlyContinue | Where-Object SessionId -eq (Get-Process -Id $PID).SessionId)[0]
    $touched = [Bm]::Input(); $clock = [Diagnostics.Stopwatch]::StartNew()
    $engines = Get-Card '\GPU Engine(*)\Utilization Percentage' $Seconds
    if ($null -eq $engines) { Start-Sleep $Seconds }
    $card = Get-Card ('\GPU Process Memory(*)\Dedicated Usage', '\GPU Process Memory(*)\Shared Usage') 0
    foreach ($p in $parts) {
        $q, $before = $held[$p.Id]
        # One that ended meanwhile, as the one that waited does once it is used.
        if (-not $q -or $q.HasExited) { continue }
        $m = [Bm]::Holds($q.Handle); $q.Refresh()
        Write-Line $Out ([ordered]@{ kind = 'holds'; bench = 'memory'; phase = $Phase; look = $Number; part = $p.Part; process = $p.Id; private_working_set = $m[0]; private_commit = $m[1]
                gpu_dedicated = Add-Up $card $p.Id '*dedicated*'; gpu_shared = Add-Up $card $p.Id '*shared*'
                cpu_percent_of_one_core = [math]::Round(($q.TotalProcessorTime.TotalMilliseconds - $before) / $clock.Elapsed.TotalMilliseconds * 100, 4)
                gpu_percent = Add-Up $engines $p.Id '*'; seconds = [math]::Round($clock.Elapsed.TotalSeconds, 2); handles = $q.HandleCount; threads = $q.Threads.Count; ok = [Bm]::Input() -eq $touched })
    }
    if ($dwm) {
        $w = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($dwm.Id)"
        Write-Line $Out ([ordered]@{ kind = 'holds'; bench = 'memory'; phase = $Phase; look = $Number; part = "Windows' compositor (dwm)"; private_working_set = [long]$w.WorkingSetPrivate; private_commit = [long]$w.PrivateBytes; gpu_dedicated = Add-Up $card $dwm.Id '*dedicated*'; gpu_shared = Add-Up $card $dwm.Id '*shared*'; ok = [Bm]::Input() -eq $touched })
    }
    Write-Host "  $Phase, look $Number"
}
function Look-Often([string]$Phase, $Only) { foreach ($i in 1..$Looks) { Look $Phase $i $Only } }

if ($Restart) {
    $back = $false
    try {
        Stop-Shell $Exe
        Start-Sleep 20
        Look-Often 'without Meniscus'
        Start-Shell $Exe; $back = $true
        $since = [Diagnostics.Stopwatch]::StartNew()
        while (-not [Bm]::Count('meniscus.Dock')) { if ($since.Elapsed.TotalSeconds -gt 30) { throw 'Meniscus did not start again within 30 seconds.' }; Start-Sleep -Milliseconds 50 }
        Look 'the first seconds' 1
        while ($since.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 200 }
        Look-Often 'a minute after the start'
        while ($since.Elapsed.TotalSeconds -lt 300) { Start-Sleep -Milliseconds 200 }
        Look-Often 'five minutes after the start'
    }
    finally { if (-not $back) { Start-Shell $Exe } }
}
else { Look-Often 'as it was found' }

# Three windows of files on a folder of our own.
$top = Join-Path $env:TEMP "meniscus-holds-$PID"
try {
    $null = [IO.Directory]::CreateDirectory($top); foreach ($i in 0..999) { [IO.File]::Create("$top\file $i.txt").Dispose() }
    $had = @(Get-Parts | Where-Object Part -eq 'files, open' | ForEach-Object Id)
    foreach ($i in 1..3) { Start-Process $Exe -ArgumentList '--files', "`"$top`""; Start-Sleep 4 }
    Start-Sleep 10
    Look-Often 'three windows of files open'
}
finally {
    # Only ours: they are closed as with their own button.
    Get-Parts | Where-Object { $_.Part -eq 'files, open' -and $_.Id -notin $had } | ForEach-Object { $q = Get-Process -Id $_.Id -ErrorAction SilentlyContinue; if ($q) { $null = $q.CloseMainWindow() } }
    Start-Sleep 3
    if (Test-Path $top) { [IO.Directory]::Delete($top, $true) }
}

if ($Replay) {
    if ([Bm]::Count('meniscus.Replay')) { Write-Line $Out ([ordered]@{ kind = 'skipped'; bench = 'memory'; phase = 'replay'; why = 'one runs already' }) }
    else {
        $data = Join-Path $env:TEMP "meniscus-replay-$PID"; $null = New-Item -ItemType Directory -Force "$data\Meniscus"
        [IO.File]::WriteAllText("$data\Meniscus\meniscus.json", '{"replay":true,"replay_seconds":30}')
        $was = $env:LOCALAPPDATA; $p = $null
        try {
            try { $env:LOCALAPPDATA = $data; $p = Start-Process $Exe -ArgumentList '--replay' -PassThru } finally { $env:LOCALAPPDATA = $was }
            # Until its thirty seconds are full.
            Start-Sleep 45
            Look-Often 'Instant Replay, 30 seconds kept' ([pscustomobject]@{ Id = $p.Id; Part = 'replay' })
        }
        finally {
            if ($p -and -not $p.HasExited) { [Bm]::Close('meniscus.Replay'); if (-not $p.WaitForExit(5000)) { Stop-Process -Id $p.Id } }
            Remove-Item $data -Recurse -Force
        }
    }
}
for ($m = 5; $m -le $Soak; $m += 5) { Start-Sleep (300 - $Seconds); Look 'left alone' ($m / 5) }
