# Packing and unpacking next to what Windows brings along: the part of dev/benchmark.ps1 that does so.  & .\dev\pack.ps1 [-Quick]
param([switch]$Quick)
& "$PSScriptRoot\benchmark.ps1" -Only zip -Quick:$Quick
