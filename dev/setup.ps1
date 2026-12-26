# A setup of one's own in target\setup-out, built as a release is but not signed: Meniscus-Setup.exe. It needs no key, and what it
# installs never asks for an update. For the real release: dev/release.ps1.   & .\dev\setup.ps1
param([string]$Out = "$PSScriptRoot\..\target\setup-out")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$target = "$root\target\setup-build"
$built = "$target\x86_64-pc-windows-gnu\release"
# Neither where updates come from nor a key: such a build has no updates.
$none = "$target\no-release"
$null = New-Item -ItemType Directory -Force $none, $Out
# What this shell had set is there again afterwards.
$mine = 'MENISCUS_RELEASE', 'MENISCUS_PAYLOAD', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTFLAGS', 'CARGO_TARGET_DIR', 'WINDRES'
$before = @(Get-ChildItem env: | Where-Object { $_.Name -in $mine -or $_.Name -like 'CARGO_PROFILE_*' })
$windres = if ($env:WINDRES) { $env:WINDRES } else { 'windres.exe' }
try {
    $before | ForEach-Object { Remove-Item "env:$($_.Name)" }
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    # No path of this PC ends up in it.
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=meniscus" -join [char]0x1f
    $env:WINDRES = $windres; $env:MENISCUS_RELEASE = $none
    function Build($What) {
        # Cargo writes what it does to the error stream, which is no error.
        $ErrorActionPreference = 'Continue'
        cargo build --manifest-path "$root\Cargo.toml" --target-dir $target --locked --release --target x86_64-pc-windows-gnu $What
        if ($LASTEXITCODE) { throw 'It did not build. What cargo said stands above.' }
    }
    Build '-p', 'meniscus', '-p', 'dialog'
    . "$PSScriptRoot\verify-build.ps1"
    $payloadCheck = Test-MeniscusBuild $built
    $env:MENISCUS_PAYLOAD = $built
    Build '-p', 'setup'
    $checked = Test-MeniscusBuild $built -IncludeSetup
    foreach ($name in $payloadCheck.Keys) { Assert-MeniscusCopy (Join-Path $built $name) $payloadCheck[$name] }
}
finally {
    $mine | ForEach-Object { Remove-Item "env:$_" -ErrorAction SilentlyContinue }
    $before | ForEach-Object { Set-Item "env:$($_.Name)" $_.Value }
}
$setup = Join-Path (Resolve-Path $Out).Path 'Meniscus-Setup.exe'
Copy-Item "$built\Meniscus-Setup.exe" $setup -Force
Assert-MeniscusCopy $setup $checked['Meniscus-Setup.exe']
"$setup"
"$((Get-Item $setup).Length) bytes, SHA-256 $((Get-FileHash $setup).Hash.ToLower())"
'It is not signed: Windows warns of an unknown publisher, and no installed Meniscus takes it as an update.'
