# Local deployment checks. Never run the program to find out whether it is safe.
# A scan is a point-in-time check. It cannot establish that software is benign.
param([switch]$ReleaseOutput, [switch]$QuickOutput)

function Assert-MeniscusProtection {
    $status = Get-MpComputerStatus -ErrorAction Stop
    if (-not $status.AntivirusEnabled -or -not $status.RealTimeProtectionEnabled -or
        $status.AMRunningMode -ne 'Normal' -or $status.DefenderSignaturesOutOfDate -ne $false) {
        throw 'Build held. Microsoft Defender must be active, current and providing real-time protection.'
    }
}

function Assert-MeniscusHistory([IO.FileInfo[]]$Files) {
    # A later clean scan does not resolve an earlier detection of the same build.
    # A normal rebuild can reuse the path. Defender history records paths, not hashes.
    foreach ($event in Get-MpThreatDetection -ErrorAction Stop) {
        foreach ($resource in $event.Resources) {
            $path = ($resource -replace '^file:_','') -replace '->.*$',''
            foreach ($file in $Files) {
                if ($path -eq $file.FullName -and
                    $event.InitialDetectionTime -ge $file.LastWriteTime.AddSeconds(-2)) {
                    throw "Build held. Defender recorded threat $($event.ThreatID) for $($file.Name) on $($event.InitialDetectionTime). Review Protection History before proceeding."
                }
            }
        }
    }
}

function Assert-MeniscusCopy([string]$Path, [string]$Expected) {
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path -ErrorAction Stop).Hash
    if (-not $Expected -or $actual -ne $Expected) {
        throw "Build held. $([IO.Path]::GetFileName($Path)) differs from the scanned file."
    }
}

function Assert-MeniscusPayload([string]$Directory, [hashtable]$Hashes) {
    # build.rs embeds two zlib streams. Check that the packed copies actually
    # occur in Setup and expand to the scanned files, even with stale Cargo output.
    # Latin-1 is a one-to-one byte mapping for an ordinal substring search on PS 5.
    $latin = [Text.Encoding]::GetEncoding(28591)
    $setup = $latin.GetString([IO.File]::ReadAllBytes((Join-Path $Directory 'Meniscus-Setup.exe')))
    $candidates = Get-ChildItem -LiteralPath (Join-Path $Directory 'build') -Directory -Filter 'setup-*'
    foreach ($name in 'Meniscus.exe','meniscus_dialog.dll') {
        $found = $false
        foreach ($folder in $candidates) {
            $path = Join-Path $folder.FullName "out\$name.z"
            if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
            $bytes = [IO.File]::ReadAllBytes($path)
            if ($bytes.Length -le 6 -or $setup.IndexOf($latin.GetString($bytes), [StringComparison]::Ordinal) -lt 0) { continue }
            # Skip the zlib header and checksum. Hash the uncompressed data directly.
            $raw = [IO.MemoryStream]::new($bytes, 2, $bytes.Length - 6, $false)
            $stream = [IO.Compression.DeflateStream]::new($raw, [IO.Compression.CompressionMode]::Decompress)
            try { $digest = (Get-FileHash -Algorithm SHA256 -InputStream $stream -ErrorAction Stop).Hash }
            finally { $stream.Dispose(); $raw.Dispose() }
            if ($digest -ne $Hashes[$name]) { throw "Build held. Installer contains a different $name." }
            $found = $true
        }
        if (-not $found) { throw "Build held. Cannot verify $name inside the installer." }
    }
}

function Test-MeniscusBuild([string]$Directory, [switch]$IncludeSetup) {
    $ErrorActionPreference = 'Stop'
    Assert-MeniscusProtection
    $names = @('Meniscus.exe', 'meniscus_dialog.dll')
    if ($IncludeSetup) { $names += 'Meniscus-Setup.exe' }
    $files = foreach ($name in $names) {
        $file = Get-Item -LiteralPath (Join-Path $Directory $name)
        if ($file.PSIsContainer -or $file.Length -eq 0 -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Build held. Expected a regular, nonempty file for $name."
        }
        $file
    }
    Assert-MeniscusHistory $files
    $hashes = @{}
    foreach ($file in $files) {
        $hashes[$file.Name] = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash
        # Retain the unresolved local detection even if the same bytes are copied
        # to a new path or Protection History expires.
        if ($hashes[$file.Name] -eq '96FD00D222B9DB3422574CB39BD5B8EEE87D027ADC20043AA3C1B41F7F9574C8') {
            throw 'Build held. This file matches a previously detected Meniscus executable.'
        }
        Start-MpScan -ScanType CustomScan -ScanPath $file.FullName | Out-Null
    }
    Assert-MeniscusProtection
    Assert-MeniscusHistory $files
    if ($IncludeSetup) { Assert-MeniscusPayload $Directory $hashes }
    foreach ($file in $files) {
        Assert-MeniscusCopy $file.FullName $hashes[$file.Name]
    }
    return $hashes
}

# Standalone check after a local build. Never launch the file under test.
if ($QuickOutput) {
    $ErrorActionPreference = 'Stop'
    $null = Test-MeniscusBuild (Join-Path $PSScriptRoot '..\target\quick\x86_64-pc-windows-gnu\release')
}

# A definition update can change the result after packaging. Check before publishing.
if ($ReleaseOutput) {
    $ErrorActionPreference = 'Stop'
    $target = Join-Path $PSScriptRoot '..\target'
    $hashes = Test-MeniscusBuild (Join-Path $target 'release-build\x86_64-pc-windows-gnu\release') -IncludeSetup
    $setup = Join-Path $target 'release-out\Meniscus-Setup.exe'
    Assert-MeniscusCopy $setup $hashes['Meniscus-Setup.exe']
    $news = Get-Content -Raw -LiteralPath (Join-Path $target 'release-out\latest.json') | ConvertFrom-Json
    Assert-MeniscusCopy $setup $news.sha256
}
