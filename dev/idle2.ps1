Add-Type -AssemblyName System.Windows.Forms
$n=Get-Process -Id 21936
1..12 | % { $n.Refresh(); $a=$n.TotalProcessorTime; $m=0; $l=[Windows.Forms.Cursor]::Position; 1..20|%{ Start-Sleep -m 100; $p=[Windows.Forms.Cursor]::Position; if($p -ne $l){$m++}; $l=$p }; $n.Refresh(); "cpu $(($n.TotalProcessorTime-$a).TotalMilliseconds) ms, pointer moved in $m of 20" }
