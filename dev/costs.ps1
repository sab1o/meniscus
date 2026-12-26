# What each setting of Instant Replay costs the graphics card and the processor: films the main screen, on which a
# small box blinks with every picture, and keeps nothing. About 8 seconds each.
param($M,$All='30x720,60x720,120x720,30x1080,60x1080,120x1080,60x1080h,120x1080h')
foreach($h in $All -split ','){
  $env:MENISCUS_HOW=$h; $env:MENISCUS_CLASS='32768'
  $p=Start-Process $M 'what_a_film_holds','--ignored' -PassThru -WindowStyle Hidden; Start-Sleep -m 2200
  $c0=$p.TotalProcessorTime.TotalMilliseconds; $t=[Diagnostics.Stopwatch]::StartNew()
  $s=(Get-Counter "\GPU Engine(pid_$($p.Id)_*)\Utilization Percentage","\GPU Process Memory(pid_$($p.Id)_*)\Dedicated Usage" -SampleInterval 3).CounterSamples
  $p.Refresh(); $cpu=($p.TotalProcessorTime.TotalMilliseconds-$c0)/$t.ElapsedMilliseconds*100/[Environment]::ProcessorCount
  $e=$s | ?{$_.Path -match 'utilization' -and $_.CookedValue -gt 0.05} | Group-Object {($_.Path -replace '.*engtype_','') -replace '\).*',''} | %{ '{0} {1:n1} %' -f $_.Name,($_.Group | Measure-Object CookedValue -Sum).Sum }
  $v=($s | ?{$_.Path -match 'dedicated'} | Measure-Object CookedValue -Sum).Sum/1MB
  '{0,-10} cpu {1:n2} %  card {2:n0} MB  {3}' -f $h,$cpu,$v,($e -join ', ')
  if(!$p.WaitForExit(10000)){ $p.Kill() }
}
