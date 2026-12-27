#Requires -Version 5.1
# Run after cargo fetch --locked, before compiling the project: with Windows PowerShell or a newer one.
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
$sha = [Security.Cryptography.SHA256]::Create()
$retry = if ($PSVersionTable.PSVersion.Major -ge 7) { @{ MaximumRetryCount = 2 } } else { @{ UseBasicParsing = $true } }

# The files in an unpacked .crate, as [name, SHA-256]. Anything that is no plain file or folder ends the check.
function Read-Tar([byte[]]$all, [string]$package) {
    $ascii = [Text.Encoding]::ASCII; $utf8 = [Text.Encoding]::UTF8
    $word = { param($at, $long) $n = [Array]::IndexOf($all, [byte]0, $at, $long); $utf8.GetString($all, $at, $(if ($n -lt 0) { $long } else { $n - $at })) }
    $next = ''; $ended = $false
    for ($at = 0; $at + 512 -le $all.Length;) {
        if ($all[$at] -eq 0) { $ended = $true; break }
        # The sum of the head, its own field counted as blanks.
        $sum = 256; for ($i = 0; $i -lt 512; $i++) { if ($i -lt 148 -or $i -ge 156) { $sum += $all[$at + $i] } }
        if ($sum -ne [Convert]::ToInt64((& $word ($at + 148) 8).Trim(), 8)) { throw "Damaged archive of $package." }
        $size = [Convert]::ToInt64((& $word ($at + 124) 12).Trim(), 8)
        $kind = [char]$all[$at + 156]; $name = & $word $at 100
        if ($ascii.GetString($all, $at + 257, 6) -ceq "ustar`0" -and ($before = & $word ($at + 345) 155)) { $name = "$before/$name" }
        $data = $at + 512
        if ($size -lt 0 -or $data + $size -gt $all.Length) { throw "Damaged archive of $package." }
        $at = $data + [Math]::Ceiling($size / 512) * 512
        if ($kind -ceq 'L') { $next = $utf8.GetString($all, $data, $size).TrimEnd([char]0); continue }
        if ($kind -ceq 'x') {
            # Records of "length key=value" and a new line; the length is in bytes and counts itself.
            for ($p = $data; $p -lt $data + $size;) {
                $blank = [Array]::IndexOf($all, [byte]32, $p); $long = [int]$ascii.GetString($all, $p, $blank - $p)
                $pair = $utf8.GetString($all, $blank + 1, $p + $long - $blank - 2)
                if ($pair.StartsWith('size=')) { throw "Unexpected entry type in $package." }
                if ($pair.StartsWith('path=')) { $next = $pair.Substring(5) }
                $p += $long
            }
            continue
        }
        if ($next) { $name = $next; $next = '' }
        if ($kind -ceq '5') { continue }
        if ($kind -cne '0' -and $kind -ne [char]0) { throw "Unexpected entry type in $package." }
        , @($name, [BitConverter]::ToString($sha.ComputeHash($all, $data, $size)).Replace('-', ''))
    }
    if (!$ended) { throw "Damaged archive of $package." }
}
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
            $reply = Invoke-WebRequest -Uri "https://index.crates.io/$prefix/$name" -TimeoutSec 30 @retry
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
    $open = [IO.MemoryStream]::new()
    try { $gz.CopyTo($open) } finally { $gz.Dispose() }
    foreach ($entry in Read-Tar $open.ToArray() $package) {
        $path = [IO.Path]::GetFullPath((Join-Path $source $entry[0]))
        if (!$path.StartsWith("$folder\", [StringComparison]::OrdinalIgnoreCase) -or !$known.Add($path)) { throw "Invalid path in $package." }
        $is = [IO.File]::OpenRead($path)
        try { $hash = [BitConverter]::ToString($sha.ComputeHash($is)).Replace('-', '') } finally { $is.Dispose() }
        if ($hash -ne $entry[1]) { throw "Source mismatch in $($entry[0])." }
        $files++
    }
    if (!$known.Count) { throw "Empty archive for $package." }
    foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -Force -File) {
        if ($file.FullName -ne "$folder\.cargo-ok" -and !$known.Contains($file.FullName)) { throw "Unexpected file in $package ($($file.Name))." }
    }
    $count++
}
if (!$count) { throw 'No registry packages were checked.' }
"Checked $count Cargo archives and $files source files."
