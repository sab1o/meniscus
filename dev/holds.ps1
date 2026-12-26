# What every process of ours holds now, what it is made of, and what it takes over some seconds: processor, graphics
# card (engines and memory). Only reads.   & .\dev\holds.ps1 [-Name before] [-Seconds 10] [-Deep]
param([string]$Name='', [int]$Seconds=10, [switch]$Deep)
$out="$PSScriptRoot\..\target\dev\holds$Name.txt"; Remove-Item $out -EA 0
function Say($t){ $t | Out-File $out -Append -Encoding utf8 }
$all=@(Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'")
function Cpu { $h=@{}; foreach($p in $all){ $q=Get-Process -Id $p.ProcessId -EA 0; if($q){$h[$p.ProcessId]=$q.TotalProcessorTime.TotalMilliseconds} }; $h }
$ids=($all.ProcessId -join '|')
$a=Cpu; $s=[Diagnostics.Stopwatch]::StartNew()
$gpu=(Get-Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval $Seconds -MaxSamples 1 -EA 0).CounterSamples | Where-Object InstanceName -match "pid_($ids)_"
$e=$s.Elapsed.TotalMilliseconds; $b=Cpu
$vram=(Get-Counter '\GPU Process Memory(*)\Dedicated Usage','\GPU Process Memory(*)\Shared Usage' -EA 0).CounterSamples | Where-Object InstanceName -match "pid_($ids)_"
$n=[Environment]::ProcessorCount; $sum=0
foreach($p in $all){ $id=$p.ProcessId; if(-not $b.ContainsKey($id)){continue}
  $what=if($p.CommandLine -match '--(\w+)'){$Matches[1]}else{'shell'}
  $w=Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$id"; $q=Get-Process -Id $id; $sum+=$w.WorkingSetPrivate
  $g=($gpu | Where-Object InstanceName -like "pid_${id}_*" | Measure-Object CookedValue -Sum).Sum
  $v=$vram | Where-Object InstanceName -like "pid_${id}_*"
  Say ("{0,-8} {1,6} own {2,5:n1} MB  commit {3,6:n1} MB  handles {4,4} threads {5,2}  cpu {6,6:n3} %  gpu {7,5:n2} %  card {8,6:n1} MB, shared {9,5:n1} MB" -f $what,$id,($w.WorkingSetPrivate/1MB),($q.PrivateMemorySize64/1MB),$q.HandleCount,$q.Threads.Count,(($b[$id]-$a[$id])/$e/$n*100),$g,(($v|Where-Object Path -like '*dedicated*'|Measure-Object CookedValue -Sum).Sum/1MB),(($v|Where-Object Path -like '*shared*'|Measure-Object CookedValue -Sum).Sum/1MB)) }
Say ("together {0:n1} MB" -f ($sum/1MB))
if($Deep){ foreach($p in $all){ if($p.CommandLine -match '--(stay|ready|standby)'){continue}; Say $p.CommandLine; Say (& "$PSScriptRoot\memory.ps1" -Id $p.ProcessId) } }
Say 'alldone'
