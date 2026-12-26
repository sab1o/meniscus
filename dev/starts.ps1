# Starts the installed dock anew a few times and tells what it holds at rest: before the first panel, after Start
# was open, and after a longer rest.   & .\dev\starts.ps1 [-Name x] [-Times 2]
param([string]$Name='', [int]$Times=2)
$t="$PSScriptRoot\..\target\dev"; $out="$t\starts$Name.txt"; Remove-Item $out -EA 0; . "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"
function Say($s){ $s | Out-File $out -Append -Encoding ascii }
$null=& "$PSScriptRoot\memory.ps1" -Id $PID
function Dock { $d=[S]::All('meniscus.Dock'); if(!$d){ return 0 }; $id=0; [void][S]::GetWindowThreadProcessId($d[0],[ref]$id); $id }
function Own($id){ (([Mem]::Of($id) -split "`r?`n") -match '^all' | Select-Object -First 1) -replace 'all ','' }
foreach($i in 1..$Times){
  if(!(Alone)){ Say 'stopped: in use'; break }
  if($i -gt 1){ & "$PSScriptRoot\update.ps1" }
  Start-Sleep 16; $id=Dock; $a=Own $id
  Start-Sleep 16; $b=Own $id
  if(!(Alone)){ Say 'stopped: in use'; break }
  Tap 0x5B 20; Mark; Start-Sleep -m 900; $o=Own $id; if(Alone){ Tap 0x1B 15; Mark }
  Start-Sleep 9; $c=Own $id; Start-Sleep 20
  Say "start $i, dock $id`: 16 s after it $a, 32 s $b; Start open $o; 9 s after it $c, 29 s $(Own $id)" }
Say 'alldone'
