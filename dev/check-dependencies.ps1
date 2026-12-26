#Requires -Version 7.4
# Run with pwsh after cargo fetch --locked, before compiling the project.
# No project binary, build script or dependency code is run by this check.
# -CheckRegistry additionally requests the public package records from crates.io.
# This workspace uses the default Cargo sparse registry on Windows.
param([switch]$CheckRegistry)
$ErrorActionPreference = 'Stop'
$homeDir = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$index = 'index.crates.io-1949cf8c6b5b557f'
$cache = Join-Path $homeDir "registry\cache\$index"
$source = Join-Path $homeDir "registry\src\$index"
$lock = Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\Cargo.lock') -Raw
$count = 0
$files = 0
$records = @{}
foreach ($section in ($lock -split '(?m)^\[\[package\]\]\s*')) {
    if ($section -notmatch '(?m)^source\s*=') { continue }
    if ($section -notmatch '^name = "([a-z0-9_-]+)"\s+version = "([a-z0-9.+-]+)"\s+source = "registry\+https://github.com/rust-lang/crates.io-index"\s+checksum = "([a-f0-9]{64})"') {
        throw 'Unexpected dependency source or lockfile format. Review the lockfile before building.'
    }
    $name, $version, $expected = $Matches[1], $Matches[2], $Matches[3]
    $package = "$name-$version"
    if ($CheckRegistry) {
        if (!$records.ContainsKey($name)) {
            $prefix = switch ($name.Length) {
                1 { '1' }
                2 { '2' }
                3 { "3/$($name[0])" }
                default { "$($name.Substring(0,2))/$($name.Substring(2,2))" }
            }
            $reply = Invoke-WebRequest -Uri "https://index.crates.io/$prefix/$name" -TimeoutSec 30 -MaximumRetryCount 2
            $lines = if ($reply.Content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($reply.Content) } else { $reply.Content }
            $records[$name] = @($lines -split '\r?\n' | Where-Object { $_ } | ConvertFrom-Json)
        }
        $row = @($records[$name] | Where-Object { $_.vers -ceq $version -and $_.name -ceq $name })
        if ($row.Count -ne 1 -or $row[0].cksum -ne $expected) { throw "$package does not match the public registry." }
        if ($row[0].yanked -ne $false) { throw "$package is withdrawn or its status is unknown. Review it before release." }
    }
    $archive = Join-Path $cache "$package.crate"
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expected) { throw "$package archive mismatch." }
    $folder = [IO.Path]::GetFullPath((Join-Path $source $package))
    $known = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $gz = [IO.Compression.GZipStream]::new([IO.File]::OpenRead($archive), [IO.Compression.CompressionMode]::Decompress)
    $tar = [System.Formats.Tar.TarReader]::new($gz)
    try {
        while ($entry = $tar.GetNextEntry()) {
            if ($entry.EntryType -eq 'Directory') { continue }
            if ($entry.EntryType -notin 'RegularFile','V7RegularFile') { throw "Unexpected entry type in $package." }
            $path = [IO.Path]::GetFullPath((Join-Path $source $entry.Name))
            if (!$path.StartsWith("$folder\", [StringComparison]::OrdinalIgnoreCase) -or !$known.Add($path)) { throw "Invalid path in $package." }
            $bytes = if ($entry.Length) { [Security.Cryptography.SHA256]::HashData($entry.DataStream) } else { [Security.Cryptography.SHA256]::HashData([byte[]]@()) }
            if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne [Convert]::ToHexString($bytes)) { throw "Source mismatch in $($entry.Name)." }
            $files++
        }
    } finally { $tar.Dispose(); $gz.Dispose() }
    if (!$known.Count) { throw "Empty archive for $package." }
    foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -Force -File) {
        if ($file.FullName -ne "$folder\.cargo-ok" -and !$known.Contains($file.FullName)) { throw "Unexpected file in $package ($($file.Name))." }
    }
    $count++
}
if (!$count) { throw 'No registry packages were checked.' }
"Checked $count Cargo archives and $files source files."
