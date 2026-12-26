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
        # zlib streams for the two inert strings above
        $app = [byte[]](120,156,75,44,40,0,0,2,118,1,66)
        $dll = [byte[]](120,156,203,201,76,42,74,44,170,4,0,11,163,2,246)
        [IO.File]::WriteAllBytes("$out\Meniscus.exe.z", $app)
        [IO.File]::WriteAllBytes("$out\meniscus_dialog.dll.z", $dll)
        [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", ($app + $dll))
        $ok = Test-MeniscusBuild $run -IncludeSetup
        if ($ok.Count -ne 3 -or $state.scans -ne 3) { throw 'Missing scan' }
        foreach ($mode in 'disabled','stale','historyError','prior','alert','error','wrongPayload','absentPayload','modified','missing') {
            $state.mode = $mode
            $state.scans = 0
            if ($mode -eq 'wrongPayload') { [IO.File]::WriteAllText("$run\Meniscus.exe", 'other app') }
            if ($mode -eq 'absentPayload') { [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", $app) }
            if ($mode -eq 'missing') { Remove-Item -LiteralPath "$run\Meniscus-Setup.exe" }
            $err = $null
            try { $null = Test-MeniscusBuild $run -IncludeSetup } catch { $err = $_ }
            if ($mode -eq 'wrongPayload') { [IO.File]::WriteAllText("$run\Meniscus.exe", 'app') }
            if ($mode -eq 'absentPayload') { [IO.File]::WriteAllBytes("$run\Meniscus-Setup.exe", ($app + $dll)) }
            if (-not $err) { throw "Expected failure for $mode" }
            if ($mode -eq 'prior' -and $state.scans) { throw 'Ignored earlier detection' }
            if ($mode -eq 'alert' -and -not $state.scans) { throw 'Missing post-scan check' }
        }
        'Build verification tests passed.'
    }
    finally {
        foreach ($name in $names) { Remove-Item -LiteralPath (Join-Path $run $name) -ErrorAction SilentlyContinue }
        foreach ($name in 'Meniscus.exe.z','meniscus_dialog.dll.z') {
            Remove-Item -LiteralPath (Join-Path $out $name) -ErrorAction SilentlyContinue
        }
        foreach ($dir in $out, "$run\build\setup-test", "$run\build", $run) { [IO.Directory]::Delete($dir, $false) }
    }
}
