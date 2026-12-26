# Packing 5,000 files of 32 KB made up here: ours (the test program given) against what Windows brings along.
param([string]$Test,[string]$Out="$PSScriptRoot\..\target\dev\pack.txt")
$top=Join-Path $env:TEMP "meniscus-pack-$PID"; $from="$top\small"; $r=New-Object Random 7
foreach($i in 0..4999){ if($i%100 -eq 0){$d="$from\$($i/100)"; $null=New-Item -ItemType Directory -Force $d}
  $b=New-Object Text.StringBuilder; while($b.Length -lt 32768){[void]$b.Append("line $($r.Next()) of $($r.Next(64))`n")}; [IO.File]::WriteAllText("$d\file $i.txt",$b.ToString()) }
$o=@(); $env:MENISCUS_PACK=$from; $o+=(& $Test packing --ignored --nocapture | Select-String 'bytes' | % { "ours $_" })
$ProgressPreference='SilentlyContinue'
$t=[Diagnostics.Stopwatch]::StartNew(); & C:\Windows\System32\tar.exe -a -cf "$top\t.zip" -C $top small; $o+="tar -a: $($t.Elapsed.TotalSeconds.ToString('0.00')) s $((gi "$top\t.zip").Length) bytes"
$t=[Diagnostics.Stopwatch]::StartNew(); Compress-Archive $from "$top\c.zip"; $o+="Compress-Archive: $($t.Elapsed.TotalSeconds.ToString('0.00')) s $((gi "$top\c.zip").Length) bytes"
Remove-Item -Recurse -Force $top; $o+='alldone'; $o|Out-File $Out -Encoding utf8
