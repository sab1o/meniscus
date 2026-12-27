# Isolated policy tests. These functions are local stand-ins. No system settings
# change, no binary is run and no real Defender alert is generated.
$ErrorActionPreference = 'Stop'
& {
    . "$PSScriptRoot\verify-build.ps1"
    $run = Join-Path ([IO.Path]::GetTempPath()) ('meniscus-preflight-' + [Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $run
    $state = @{ mode = 'normal'; scans = 0 }
    function Get-MpComputerStatus {
        [pscustomobject]@{
            AntivirusEnabled = $true
            RealTimeProtectionEnabled = ($state.mode -ne 'disabled')
            AMRunningMode = 'Normal'
            DefenderSignaturesOutOfDate = ($state.mode -eq 'stale')
        }
    }
    function Get-MpThreatDetection {
        if ($state.mode -eq 'historyError') { throw 'History unavailable' }
        if ($state.mode -eq 'prior' -or ($state.mode -eq 'alert' -and $state.scans)) {
            [pscustomobject]@{
                Resources = @("file:_$run\Meniscus.exe")
                InitialDetectionTime = Get-Date
                ThreatID = 123
            }
        }
    }
    function Start-MpScan($ScanType, $ScanPath) {
        $state.scans++
        if ($state.mode -eq 'error') { throw 'Scan unavailable' }
        if ($state.mode -eq 'modified') { Add-Content -LiteralPath $ScanPath -Value 'changed' }
    }
    try {
        $names = 'Meniscus.exe', 'meniscus_dialog.dll', 'Meniscus-Setup.exe'
        $out = Join-Path $run 'build\setup-test\out'
        $null = New-Item -ItemType Directory -Path $out -Force
        [IO.File]::WriteAllText("$run\Meniscus.exe", 'app')
        [IO.File]::WriteAllText("$run\meniscus_dialog.dll", 'library')
        # LZMS streams for the two inert strings above via Windows cabinet.dll
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MeniscusTestLzms {
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CreateCompressor(uint alg, IntPtr alloc, out IntPtr h);
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool Compress(IntPtr h, byte[] src, UIntPtr srcLen, byte[] dst, UIntPtr dstCap, out UIntPtr dstLen);
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CloseCompressor(IntPtr h);
    public static byte[] Pack(byte[] raw) {
        IntPtr h;
        if (!CreateCompressor(5, IntPtr.Zero, out h)) throw new Exception("CreateCompressor(LZMS) failed");
        try {
            UIntPtr need;
            Compress(h, raw, (UIntPtr)raw.Length, null, UIntPtr.Zero, out need);
            byte[] buf = new byte[(int)need];
            UIntPtr got;
            if (!Compress(h, raw, (UIntPtr)raw.Length, buf, need, out got)) throw new Exception("Compress failed");
            Array.Resize(ref buf, (int)got);
            return buf;
        } finally {
            CloseCompressor(h);
        }
    }
}
'@
        $appBytes = [Text.Encoding]::ASCII.GetBytes('app')
        $dllBytes = [Text.Encoding]::ASCII.GetBytes('library')
        $solid = [MeniscusTestLzms]::Pack($appBytes + $dllBytes)
        [IO.File]::WriteAllBytes("$out\payload.lzms", $solid)
        [IO.File]::WriteAllText("$out\payload.tsv", "Meniscus.exe`t0`t$($appBytes.Length)`nmeniscus_dialog.dll`t$($appBytes.Length)`t$($dllBytes.Length)`n")
        [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", $solid)
        $ok = Test-MeniscusBuild $run -IncludeSetup
        if ($ok.Count -ne 3 -or $state.scans -ne 3) { throw 'Missing scan' }
        foreach ($mode in 'disabled','stale','historyError','prior','alert','error','wrongPayload','absentPayload','modified','missing') {
            $state.mode = $mode
            $state.scans = 0
            if ($mode -eq 'wrongPayload') { [IO.File]::WriteAllText("$run\Meniscus.exe", 'other app') }
            if ($mode -eq 'absentPayload') { [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", $appBytes) }
            if ($mode -eq 'missing') { Remove-Item -LiteralPath "$run\Meniscus-Setup.exe" }
            $err = $null
            try { $null = Test-MeniscusBuild $run -IncludeSetup } catch { $err = $_ }
            if ($mode -eq 'wrongPayload') { [IO.File]::WriteAllText("$run\Meniscus.exe", 'app') }
            if ($mode -eq 'absentPayload') { [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", $solid) }
            if (-not $err) { throw "Expected failure for $mode" }
            if ($mode -eq 'prior' -and $state.scans) { throw 'Ignored earlier detection' }
            if ($mode -eq 'alert' -and -not $state.scans) { throw 'Missing post-scan check' }
        }
        'Build verification tests passed.'
    }
    finally {
        foreach ($name in $names) { Remove-Item -LiteralPath (Join-Path $run $name) -ErrorAction SilentlyContinue }
        foreach ($name in 'payload.lzms','payload.tsv') {
            Remove-Item -LiteralPath (Join-Path $out $name) -ErrorAction SilentlyContinue
        }
        foreach ($dir in $out, "$run\build\setup-test", "$run\build", $run) { [IO.Directory]::Delete($dir, $false) }
    }
}
