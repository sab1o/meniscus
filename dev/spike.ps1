# What each process of Meniscus holds, about twice a second, while you do something: its lowest, highest and last number.
#   powershell -NoProfile -ExecutionPolicy Bypass -File spike.ps1 [-Seconds 30]
# "in RAM" is what a task manager shows. "reserved" is what Windows has promised it, in RAM or not. Only reads.
param([int]$Seconds = 30)
$all = @{}
$until = (Get-Date).AddSeconds($Seconds)
"Reading for $Seconds s. Take a screenshot in the middle, then leave it alone."
while ((Get-Date) -lt $until) {
    foreach ($p in Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "Name LIKE 'Meniscus%'") {
        $id = [int]$p.IDProcess
        if (-not $all[$id]) {
            $line = (Get-CimInstance Win32_Process -Filter "ProcessId=$id").CommandLine
            $all[$id] = @{ What = $(if ($line -match '--ready') { 'ready' } elseif ($line -match '--(\w+)') { $Matches[1] } else { 'shell' }); Ram = @(); Reserved = @() }
        }
        $all[$id].Ram += $p.WorkingSetPrivate / 1MB
        $all[$id].Reserved += $p.PrivateBytes / 1MB
    }
    Start-Sleep -Milliseconds 300
}
'{0,-8} {1,6}   {2,-30} {3}' -f 'what', 'id', 'in RAM: lowest highest last', 'reserved: lowest highest last (MB)'
foreach ($id in $all.Keys) {
    $r = $all[$id].Ram | Measure-Object -Minimum -Maximum
    $c = $all[$id].Reserved | Measure-Object -Minimum -Maximum
    '{0,-8} {1,6}   {2,8:n1} {3,8:n1} {4,8:n1}      {5,8:n1} {6,8:n1} {7,8:n1}' -f $all[$id].What, $id, $r.Minimum, $r.Maximum, $all[$id].Ram[-1], $c.Minimum, $c.Maximum, $all[$id].Reserved[-1]
}
