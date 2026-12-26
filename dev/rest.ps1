# The memory of the installed shell that is its own (private working set), process by process, and the sum.
$all = Get-CimInstance Win32_Process -Filter "Name='Meniscus.exe'"
$sum = 0
foreach ($p in $all) {
    $own = (Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.ProcessId)").WorkingSetPrivate / 1MB
    $sum += $own
    $what = if ($p.CommandLine -match '--(\w+)') { $Matches[1] } else { 'shell' }
    '{0,-8} {1,6}  {2,6:n1} MB  since {3:HH:mm:ss}' -f $what, $p.ProcessId, $own, $p.CreationDate
}
'together         {0,6:n1} MB' -f $sum
