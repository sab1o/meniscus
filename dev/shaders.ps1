# Compiles crates/render/src/glass/glass.hlsl to the bytecode kept beside it, with the Windows SDK's
# fxc. Run it after changing the shader. Cross-building from Linux then needs no shader compiler.
$ErrorActionPreference = 'Stop'
$glass = Join-Path $PSScriptRoot '..\crates\render\src\glass'
$fxc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\fxc.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (!$fxc) { throw 'fxc.exe is missing: install the Windows SDK' }
foreach ($stage in @(('vertex', 'vs_5_0', 'glass.vs.cso'), ('pixel', 'ps_5_0', 'glass.ps.cso'))) {
    & $fxc.FullName /nologo /O3 /Qstrip_debug /Qstrip_reflect /E $stage[0] /T $stage[1] /Fo (Join-Path $glass $stage[2]) (Join-Path $glass 'glass.hlsl')
    if ($LASTEXITCODE) { throw "$($stage[0]): fxc failed" }
}
