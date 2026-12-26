# What the writer of the search index takes: time, processor and memory at its highest.  & .\dev\index.ps1 <exe> [out]
param([string]$Exe="$env:USERPROFILE\Meniscus\Meniscus.exe",[string]$Out="$PSScriptRoot\..\target\dev\index.txt")
$o=@()
foreach($i in 1..3){ $s=[Diagnostics.Stopwatch]::StartNew(); $p=Start-Process $Exe '--index' -PassThru; $h=$p.Handle; $peak=0;$set=0; while(-not $p.HasExited){ $p.Refresh(); try{ $peak=[math]::Max($peak,$p.PeakPagedMemorySize64); $set=[math]::Max($set,$p.PeakWorkingSet64) }catch{}; Start-Sleep -Milliseconds 5 }
 $o+=("{0,6:n0} ms  {1,6:n0} ms of processor  private {2,5:n0} MB  in all {3,5:n0} MB" -f $s.Elapsed.TotalMilliseconds,$p.TotalProcessorTime.TotalMilliseconds,($peak/1MB),($set/1MB)); Start-Sleep -Milliseconds 300 }
$n=Get-ChildItem "$env:LOCALAPPDATA\Meniscus\names"; $o+=($n|ForEach-Object{"$($_.Name) $($_.Length)"}); $o+='alldone'; $o|Out-File $Out -Encoding utf8
