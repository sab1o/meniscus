# How long a cold Files window takes, step by step. Opens and closes some on the main screen: only while nobody is at the PC.
param([string]$At='C:\Windows',[int]$Times=10,[string]$Exe='')
$root=Split-Path $PSScriptRoot; if(!$Exe){$Exe="$root\target\quick\x86_64-pc-windows-gnu\release\Meniscus.exe"}
if([double](& "$PSScriptRoot\away.ps1") -lt 45){'Somebody is at the PC.';return}
$out="$root\target\dev\open.txt"; $env:MENISCUS_OPEN=$out; $all=@{}; $names=@()
foreach($n in 0..$Times){ if(Test-Path $out){Remove-Item $out}
  $since=[DateTime]::UtcNow.ToFileTimeUtc(); $p=Start-Process $Exe -ArgumentList '--files',"`"$At`"",'--since',$since -PassThru
  $t=0; while(!(Test-Path $out) -and $t++ -lt 150){Start-Sleep -m 20}; [void]$p.WaitForExit(4000); Start-Sleep -m 150
  if($n){foreach($l in Get-Content $out){$v,$w=$l -split ' ',2; if(!$all[$w]){$all[$w]=@();$names+=$w}; $all[$w]+=[double]::Parse($v,[Globalization.CultureInfo]::InvariantCulture)}} }
foreach($w in $names){$a=@($all[$w]|sort); '{0,7:n1} ms  {1,6:n1} to {2,6:n1}  {3}' -f $a[[int][math]::Floor($a.Count/2)],$a[0],$a[-1],$w}
