# Measures Meniscus and writes down every run, the bad ones too. In Windows PowerShell, on a PC that nobody uses meanwhile:
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1                     copying, ZIP, search, folders, memory
#   powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -Only copy,search   some of them
#   powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -All                and what restarts Meniscus or presses keys
#   powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -Short              only what the README shows, five runs of each: a third of the time
#   powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -Quick              does it work at all? Its numbers are no result
#
# What comes out is in target\benchmark\<day>-<version>: runs.jsonl, environment.json, runs.csv and SUMMARY.md. How each part
# is measured stands in benchmarks\methodology. It works in temporary folders that it makes and takes away, and changes no
# setting. Copying, ZIP and search are built here as a release is; folders, memory and frames are those of the Meniscus
# that is installed: say with -AppIs what that is, as "the setup of release 1.0.0".
param(
    [string[]]$Only,  # copy, zip, search, folders, memory, frames
    [switch]$All, [switch]$Quick, [switch]$Short, [switch]$NoBuild,
    [int]$Trials = 0, [int]$Warmups = 1, [int]$Seed = 7,
    [string]$OtherDrive = '',  # as D: to copy to a second drive too
    [int]$Soak = 0,  # with memory: so many minutes of rest at the end
    [string]$AppIs = '', [string]$Exe = "$env:USERPROFILE\Meniscus\Meniscus.exe", [string]$Out = ''
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
if ($env:OS -ne 'Windows_NT') { throw 'Only on Windows.' }
. "$PSScriptRoot\benchmark-common.ps1"
$every = 'copy', 'zip', 'search', 'folders', 'memory', 'frames'
# -File hands "copy,search" over as one word.
$Only = @($Only | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$odd = @($Only | Where-Object { $_ -notin $every }); if ($odd) { throw "There is no part called $($odd -join ', '). There are: $($every -join ', ')." }
$parts = if ($Only) { $Only } elseif ($All) { $every } else { 'copy', 'zip', 'search', 'folders', 'memory' }
$version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"), '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not $Out) {
    $name = "$(Get-Date -Format yyyy-MM-dd)-$version$(if ($Quick) { '-trial' })"
    for ($n = 1; ; $n++) { $Out = "$root\target\benchmark\$name$(if ($n -gt 1) { "-$n" })"; if (-not (Test-Path $Out)) { break } }
}
if (Test-Path "$Out\runs.jsonl") { throw "There are results in $Out already. They are not written over." }
$null = New-Item -ItemType Directory -Force $Out
$Out = (Resolve-Path $Out).Path; $runs = "$Out\runs.jsonl"

# ---- is this a moment to measure?

$installed = @($parts | Where-Object { $_ -in 'folders', 'memory', 'frames' })
if ($installed) {
    if (-not (Test-Path $Exe)) { throw "$($installed -join ', ') need an installed Meniscus. There is none at the usual place: give it with -Exe, or leave them out with -Only." }
    if (-not [Bm]::Count('meniscus.Dock')) { throw "Meniscus does not run. Start it, wait a minute, and come back." }
    if (-not $AppIs) { Write-Warning 'What is installed was not told (-AppIs "the setup of release 1.0.0"). It will stand in the results as not told.' }
}
if ('copy' -in $parts -or 'zip' -in $parts) {
    foreach ($d in @($env:TEMP[0], $OtherDrive[0]) | Where-Object { $_ }) {
        if (-not $Quick -and (Get-Volume -DriveLetter $d).SizeRemaining -lt 8GB) { throw "Drive ${d}: has less than 8 GB free." }
    }
    if ($OtherDrive -and $OtherDrive -notmatch '^[A-Za-z]:\\?$') { throw '-OtherDrive is a drive, as D:' }
    if ($OtherDrive -and $OtherDrive[0] -eq $env:TEMP[0]) { throw 'The other drive is the one that everything else is on.' }
}
Write-Host "Looking at this PC ..."
$here = & "$PSScriptRoot\benchmark-environment.ps1" -Exe $Exe -OtherDrive $OtherDrive -AppIs $AppIs
$here.asked = [ordered]@{ parts = @($parts); trial_run = [bool]$Quick; short = [bool]$Short; trials = $Trials; warmups = $Warmups; seed = $Seed }
[IO.File]::WriteAllText("$Out\environment.json", (ConvertTo-Json $here -Depth 6) + "`n", $utf)
if ($here.power.source -eq 'Offline') { Write-Warning 'This PC runs on its battery. That makes everything slower.' }
if ($here.defender.real_time_protection -eq $false) { Write-Warning "Defender's real-time protection is off. Copying and ZIP are then faster than on a usual PC: it stands in the results." }
if ($here.meniscus.source_changed) { Write-Warning 'There are changes here that are not committed. The commit in the results is not all of what is measured.' }

# ---- the test programs, built as a release is: whatever dev/env.sh has set does not count here

$target = "$root\target\benchmark-build"
function Build {
    $before = @(Get-ChildItem env: | Where-Object { $_.Name -like 'CARGO_PROFILE_*' -or $_.Name -in 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'MENISCUS_PAYLOAD', 'CARGO_TARGET_DIR' })
    $windres = $env:WINDRES
    try {
        $before | ForEach-Object { Remove-Item "env:$($_.Name)" }
        if (-not $env:WINDRES) { $env:WINDRES = 'windres.exe' }
        # Cargo writes what it does to the error stream, which is no error.
        $ErrorActionPreference = 'Continue'
        $said = cargo test --manifest-path "$root\Cargo.toml" --target-dir $target --locked --release --target x86_64-pc-windows-gnu -p meniscus -p seek --no-run --message-format=json
        if ($LASTEXITCODE) { throw 'It did not build. What cargo said stands above.' }
        $tests = @{}
        foreach ($l in $said) { if ("$l" -like '*"executable":"*') { $j = ConvertFrom-Json $l; if ($j.profile.test) { $tests[$j.target.name.ToLower()] = $j.executable } } }
        [IO.File]::WriteAllText("$target\tests.json", (ConvertTo-Json $tests), $utf)
    }
    finally { $env:WINDRES = $windres; $before | ForEach-Object { Set-Item "env:$($_.Name)" $_.Value } }
}
if ('copy' -in $parts -or 'zip' -in $parts -or 'search' -in $parts) {
    if (-not $NoBuild) { Write-Host 'Building the measurements as a release is built. This takes minutes ...'; Build }
    if (-not (Test-Path "$target\tests.json")) { throw 'Nothing is built yet: leave -NoBuild out once.' }
    $tests = ConvertFrom-Json ([IO.File]::ReadAllText("$target\tests.json"))
}

# ---- the parts

$wrong = @()
# A part that goes wrong is told and written down, and the next one runs all the same.
function Part([string]$Name, $Do) {
    Write-Host "`n== $Name"
    $clock = [Diagnostics.Stopwatch]::StartNew(); $why = $null
    try { & $Do } catch { $why = "$_" }
    $clean = if ($why) { $why.Replace($env:USERPROFILE, '~').Replace($root, '.') }
    Write-Line $runs ([ordered]@{ kind = 'part'; part = $Name; ok = -not $why; error = $clean; seconds = [math]::Round($clock.Elapsed.TotalSeconds) })
    if ($why) { $script:wrong += $Name; Write-Warning "$Name went wrong: $why" }
}
# Starts a test program with these variables, for this one run.
function Test([string]$Program, [string]$Name, [hashtable]$With) {
    try {
        foreach ($k in $With.Keys) { Set-Item "env:$k" "$($With[$k])" }
        $ErrorActionPreference = 'Continue'
        & $Program --ignored --exact --nocapture $Name | Out-Host
        if ($LASTEXITCODE) { throw "Something in it went wrong ($LASTEXITCODE). Those runs are marked in the results and count in no median." }
    }
    finally { foreach ($k in $With.Keys) { Remove-Item "env:$k" -ErrorAction SilentlyContinue } }
}
function Of([int]$Usual) { if ($Trials) { $Trials } elseif ($Quick) { 2 } elseif ($Short) { [math]::Min($Usual, 5) } else { $Usual } }
$shown = @{ copy = 'small-5000,small-10000,one-large'; zip = 'small-5000' }  # of all that is copied and packed, what -Short takes
$files = @{ MENISCUS_OUT = $runs; MENISCUS_WARMUPS = $Warmups; MENISCUS_SEED = $Seed; MENISCUS_SOURCE = "$root\crates" }
if ($Quick) { $files.MENISCUS_SMALL = 1 }

[Bm]::Awake($true)
try {
    if ('copy' -in $parts) {
        if ($Short) { $files.MENISCUS_WORKLOADS = $shown.copy }
        Part 'copy' { Test $tests.meniscus 'measure::suite' ($files + @{ MENISCUS_SUITE = 'copy'; MENISCUS_TRIALS = Of 10 }) }
        if ($OtherDrive) { Part 'copy to another drive' { Test $tests.meniscus 'measure::suite' ($files + @{ MENISCUS_SUITE = 'copy'; MENISCUS_TRIALS = Of 5; MENISCUS_OTHER_DRIVE = "$($OtherDrive[0]):\" }) } }
    }
    if ('zip' -in $parts) {
        if ($Short) { $files.MENISCUS_WORKLOADS = $shown.zip }
        Part 'pack' { Test $tests.meniscus 'measure::suite' ($files + @{ MENISCUS_SUITE = 'pack'; MENISCUS_TRIALS = Of 5 }) }
        Part 'unpack' { Test $tests.meniscus 'measure::suite' ($files + @{ MENISCUS_SUITE = 'unpack'; MENISCUS_TRIALS = Of 5 }) }
    }
    if ('search' -in $parts) {
        $seek = @{ SEEK_OUT = $runs; SEEK_SEED = $Seed; SEEK_ROUNDS = $(if ($Quick) { 3 } else { 21 }) }
        Part 'search, a drive that is made up' { Test $tests.seek 'measure::names' ($seek + @{ SEEK_MEASURE = 'made'; SEEK_COUNT = $(if ($Quick) { 200000 } else { 2400000 }) }) }
        # The names of the real drives go to a folder of our own, not over the ones that the installed Meniscus has, and are gone afterwards.
        $data = Join-Path $env:TEMP "meniscus-names-$PID"
        Part 'search, the drives of this PC' {
            $null = New-Item -ItemType Directory -Force $data
            $was = $env:LOCALAPPDATA
            try {
                foreach ($n in 1..(Of 5)) { Test $tests.seek 'measure::names' ($seek + @{ SEEK_MEASURE = 'build'; SEEK_ROUND = $n; LOCALAPPDATA = $data }); $env:LOCALAPPDATA = $was; Start-Sleep 2 }
                Test $tests.seek 'measure::names' ($seek + @{ SEEK_MEASURE = 'real'; LOCALAPPDATA = $data })
            }
            finally { $env:LOCALAPPDATA = $was; Remove-Item $data -Recurse -Force }
        }
        # Three of the same words, looked for with what every Windows has. It reads all folders each time. What it finds goes nowhere: only the time is kept.
        Part 'search, with dir /s' {
            $drives = @(Get-Volume | Where-Object { $_.DriveLetter -and $_.FileSystem -eq 'NTFS' -and $_.DriveType -eq 'Fixed' } | ForEach-Object DriveLetter)
            foreach ($round in 0..$(if ($Short) { 2 } else { Of 3 })) {
                foreach ($word in 'readme', 'invoice', 'screenshot') {
                    $clock = [Diagnostics.Stopwatch]::StartNew(); $found = $false
                    foreach ($d in $drives) { cmd /d /c "dir /s /b /a ${d}:\*$word* >nul 2>nul"; if ($LASTEXITCODE -eq 0) { $found = $true } }
                    Write-Line $runs ([ordered]@{ kind = 'run'; bench = 'search-dir'; drive = 'real'; asked = $word; round = $round; warmup = $round -eq 0; ms = [math]::Round($clock.Elapsed.TotalMilliseconds, 1); ok = $found })
                    Write-Host "  $(if ($round) { "round $round" } else { '(warm-up)' }), $word`: $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s"
                }
            }
        }
    }
    if ('folders' -in $parts) { Part 'folders' { & "$PSScriptRoot\benchmark-files.ps1" -Out $runs -Exe $Exe -Trials (Of 10) -Warmups $Warmups -Sizes $(if ($Quick) { , 1000 } elseif ($Short) { 1000, 100000 } else { 1000, 10000, 100000 }) } }
    if ('memory' -in $parts) { Part 'memory' { & "$PSScriptRoot\benchmark-memory.ps1" -Out $runs -Exe $Exe -Restart:($All -and -not $Quick) -Replay:$All -Soak $Soak -Looks $(if ($Quick) { 1 } elseif ($Short) { 3 } else { 5 }) -Seconds $(if ($Quick) { 2 } else { 10 }) } }
    if ('frames' -in $parts) { Part 'frames' { & "$PSScriptRoot\benchmark-frames.ps1" -Out $runs -Exe $Exe -Trials (Of 10) } }
}
finally { [Bm]::Awake($false) }

# ---- what it comes to

if (Get-Command node -ErrorAction SilentlyContinue) {
    & node "$root\benchmarks\summary.js" $Out
    if ($LASTEXITCODE) { $wrong += 'summary' }
}
else { Write-Warning "Node is not here, so nothing was summed up. With it: node benchmarks\summary.js `"$Out`"" }
Write-Host "`nEverything is in $Out"
if ($wrong) { Write-Warning "Went wrong: $($wrong -join ', '). It stands in runs.jsonl."; exit 1 }
