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

function Expand-MeniscusLzms([byte[]]$Bytes) {
    if (-not ('MeniscusVerifyLzms' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MeniscusVerifyLzms {
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CreateDecompressor(uint alg, IntPtr alloc, out IntPtr h);
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool Decompress(IntPtr h, byte[] src, UIntPtr srcLen, byte[] dst, UIntPtr dstCap, out UIntPtr dstLen);
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CloseDecompressor(IntPtr h);
    public static byte[] Expand(byte[] packed) {
        IntPtr h;
        if (!CreateDecompressor(5, IntPtr.Zero, out h)) throw new Exception("CreateDecompressor(LZMS) failed");
        try {
            UIntPtr need;
            Decompress(h, packed, (UIntPtr)packed.Length, null, UIntPtr.Zero, out need);
            if (need == UIntPtr.Zero) throw new Exception("Invalid LZMS stream");
            byte[] outBuf = new byte[(int)need];
            UIntPtr got;
            if (!Decompress(h, packed, (UIntPtr)packed.Length, outBuf, need, out got) || got != need)
                throw new Exception("LZMS Decompress failed");
            return outBuf;
        } finally {
            CloseDecompressor(h);
        }
    }
}
'@
    }
    return [MeniscusVerifyLzms]::Expand($Bytes)
}

function Assert-MeniscusPayload([string]$Directory, [hashtable]$Hashes) {
    # build.rs embeds one solid LZMS stream (`payload.lzms`) with a manifest (`payload.tsv`).
    # Check that the exact packed stream occurs in Setup and each file expands to the scanned hash.
    # Latin-1 is a one-to-one byte mapping for an ordinal substring search on PS 5.
    $latin = [Text.Encoding]::GetEncoding(28591)
    $setup = $latin.GetString([IO.File]::ReadAllBytes((Join-Path $Directory 'Meniscus-Setup.exe')))
    $candidates = Get-ChildItem -LiteralPath (Join-Path $Directory 'build') -Directory -Filter 'setup-*'
    $verified = @{}
    foreach ($folder in $candidates) {
        $blobPath = Join-Path $folder.FullName 'out\payload.lzms'
        $tsvPath = Join-Path $folder.FullName 'out\payload.tsv'
        if (-not (Test-Path -LiteralPath $blobPath -PathType Leaf) -or -not (Test-Path -LiteralPath $tsvPath -PathType Leaf)) { continue }
        $bytes = [IO.File]::ReadAllBytes($blobPath)
        if ($bytes.Length -le 8 -or $setup.IndexOf($latin.GetString($bytes), [StringComparison]::Ordinal) -lt 0) { continue }
        $expanded = Expand-MeniscusLzms $bytes
        foreach ($line in Get-Content -LiteralPath $tsvPath) {
            if (-not $line) { continue }
            $parts = $line -split "`t"
            $name = $parts[0]
            if ($name -ne 'Meniscus.exe' -and $name -ne 'meniscus_dialog.dll') { continue }
            $off = [int]$parts[1]
            $len = [int]$parts[2]
            if ($off -lt 0 -or $len -le 0 -or ($off + $len) -gt $expanded.Length) {
                throw "Build held. Invalid payload bounds for $name."
            }
            $stream = [IO.MemoryStream]::new($expanded, $off, $len, $false)
            try { $digest = (Get-FileHash -Algorithm SHA256 -InputStream $stream -ErrorAction Stop).Hash }
            finally { $stream.Dispose() }
            if ($digest -ne $Hashes[$name]) { throw "Build held. Installer contains a different $name." }
            $verified[$name] = $true
        }
    }
    foreach ($name in 'Meniscus.exe','meniscus_dialog.dll') {
        if (-not $verified[$name]) { throw "Build held. Cannot verify $name inside the installer." }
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
