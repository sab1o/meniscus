# Makes a release in target\release-out: Meniscus-Setup.exe, latest.json and latest.json.sig. It publishes nothing.
#   & .\dev\release.ps1 -MakeKey                    once: the key every update is signed with
#   & .\dev\release.ps1 -Notes 'What is new.'       builds, signs, and checks it as an installed Meniscus would
# The version is the one in Cargo.toml. The three files belong in one release on GitHub, tagged v<version>.
# -Keys and -Release name other folders than the real ones, to try it out.
param([switch]$MakeKey, [string]$Notes = '', [string]$Keys = "$env:USERPROFILE\.meniscus-release", [string]$Release = "$PSScriptRoot\..\release")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$secret = Join-Path $Keys 'signing.key'  # only this Windows account on this PC can read it
$public = Join-Path $Release 'key.pub'
Add-Type -AssemblyName System.Core, System.Security

function ConvertTo-Hex($bytes) { -join ($bytes | ForEach-Object { $_.ToString('x2') }) }
function ConvertFrom-Hex([string]$hex) { , [byte[]](0..($hex.Length / 2 - 1) | ForEach-Object { [Convert]::ToByte($hex.Substring(2 * $_, 2), 16) }) }

if ($MakeKey) {
    if (Test-Path $secret) { throw "There is a key already: $secret. Every Meniscus that is installed trusts only that one." }
    if ((Test-Path $public) -and (Get-Content $public -Raw)) { throw "There is a public key already: $public. Its other half is not in $Keys." }
    $how = New-Object Security.Cryptography.CngKeyCreationParameters
    $how.ExportPolicy = [Security.Cryptography.CngExportPolicies]::AllowPlaintextExport
    # Not $null, which arrives as an empty name: under that Windows would keep the key.
    $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, [NullString]::Value, $how)
    $blob = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
    $null = New-Item -ItemType Directory -Force $Keys, $Release
    [IO.File]::WriteAllBytes($secret, [Security.Cryptography.ProtectedData]::Protect($blob, $null, 'CurrentUser'))
    # 8 bytes of head, then the two numbers of the public half, then the secret one.
    [IO.File]::WriteAllText($public, (ConvertTo-Hex $blob[8..71]) + "`n")
    [Array]::Clear($blob, 0, $blob.Length)
    "The key is in $secret, its public half in $public."
    'If the key is lost, as with this Windows account, no installed Meniscus takes an update any more.'
    return
}

$source = Join-Path $Release 'source.txt'
if (-not (Test-Path $source) -or (Get-Content $source -Raw) -notmatch '^\s*[\w-][\w.-]*/[\w-][\w.-]*\s*$') { throw "$source has to say owner/repo." }
if (-not (Test-Path $secret)) { throw "There is no key in $Keys. Make one once with -MakeKey." }
$half = if (Test-Path $public) { (Get-Content $public -Raw) -replace '\s' }
if ($half -notmatch '^[0-9a-f]{128}$') { throw "$public is no public key." }
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'Cargo.toml has no version.' }

# Validate the local cache before running any Cargo build scripts. The Windows
# workflow also checks the public index. Keep this release step offline.
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PSScriptRoot\check-dependencies.ps1"
if ($LASTEXITCODE) { throw 'Dependency verification failed. The release was not built.' }

# The project's own release profile, whatever dev/env.sh or another shell has set. No path of this PC ends up in it.
# What the shell had is there again after the build, or its next one would trust the key of a trial.
$before = Get-ChildItem env:
try {
    Get-ChildItem env:CARGO_PROFILE_*, env:RUSTFLAGS, env:MENISCUS_PAYLOAD -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "env:$($_.Name)" }
    if (-not $env:WINDRES) { $env:WINDRES = 'windres.exe' }
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=meniscus" -join [char]0x1f
    $env:MENISCUS_RELEASE = (Resolve-Path $Release).Path
    $target = "$root\target\release-build"
    $built = "$target\x86_64-pc-windows-gnu\release"
    function Build($what) {
        # Cargo writes what it does to the error stream, which is no error.
        $ErrorActionPreference = 'Continue'
        cargo build --manifest-path "$root\Cargo.toml" --target-dir $target --locked --offline --release --target x86_64-pc-windows-gnu $what
        if ($LASTEXITCODE) { throw 'It did not build.' }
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
    foreach ($n in 'MENISCUS_RELEASE', 'MENISCUS_PAYLOAD', 'CARGO_ENCODED_RUSTFLAGS') { Remove-Item "env:$n" -ErrorAction SilentlyContinue }
    $before | ForEach-Object { Set-Item "env:$($_.Name)" $_.Value }
}

# Nor the name of whoever built it.
foreach ($f in "$built\Meniscus.exe", "$built\meniscus_dialog.dll", "$built\Meniscus-Setup.exe") {
    $all = [IO.File]::ReadAllBytes($f)
    foreach ($as in [Text.Encoding]::GetEncoding(28591), [Text.Encoding]::Unicode) {
        if ($as.GetString($all).IndexOf("\$env:USERNAME\", [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$f has a path of this PC in it." }
    }
}

$out = "$root\target\release-out"
$null = New-Item -ItemType Directory -Force $out
$setup = "$out\Meniscus-Setup.exe"; $news = "$out\latest.json"
foreach ($f in $setup, $news, "$news.sig") { if (Test-Path $f) { Remove-Item $f } }
Copy-Item "$built\Meniscus-Setup.exe" $setup
Assert-MeniscusCopy $setup $checked['Meniscus-Setup.exe']
$words = [ordered]@{ version = $version; file = 'Meniscus-Setup.exe'; size = (Get-Item $setup).Length; sha256 = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower(); notes = $Notes } | ConvertTo-Json -Compress
[IO.File]::WriteAllText($news, $words)
# Keep the update key encrypted throughout compilation and verification.
$blob = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($secret), $null, 'CurrentUser')
try {
    if ((ConvertTo-Hex $blob[8..71]) -ne $half) { throw "The key in $Keys is not the other half of $public." }
    $key = [Security.Cryptography.CngKey]::Import($blob, [Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
}
finally { [Array]::Clear($blob, 0, $blob.Length) }
try {
    $signer = New-Object Security.Cryptography.ECDsaCng $key
    try {
        $signer.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
        [IO.File]::WriteAllText("$news.sig", (ConvertTo-Hex $signer.SignData([IO.File]::ReadAllBytes($news))))
    }
    finally { $signer.Dispose() }
}
finally { $key.Dispose() }

# Its own look at it: by the public half alone, and by the very program that will ask for updates.
$head = [byte[]](0x45, 0x43, 0x53, 0x31, 32, 0, 0, 0)
$check = New-Object Security.Cryptography.ECDsaCng ([Security.Cryptography.CngKey]::Import([byte[]]($head + (ConvertFrom-Hex $half)), [Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob))
$check.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
if (-not $check.VerifyData([IO.File]::ReadAllBytes($news), (ConvertFrom-Hex (Get-Content "$news.sig" -Raw)))) { throw 'The signature is not good.' }
Assert-MeniscusCopy "$built\Meniscus.exe" $checked['Meniscus.exe']
Assert-MeniscusCopy "$built\meniscus_dialog.dll" $checked['meniscus_dialog.dll']
$run = Start-Process "$built\Meniscus.exe" -ArgumentList '--update-verify', "`"$out`"" -Wait -PassThru
if ($run.ExitCode) { throw "Meniscus itself would not take this release ($($run.ExitCode))." }
"Meniscus $version, signed and checked, in $out`:"
Get-ChildItem $setup, $news, "$news.sig" | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.Name }
