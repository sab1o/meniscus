# Real pictures and films of the running Meniscus for the README: `media/`. Real terminal; waits until nobody uses the PC.
# On a new desktop of its own, so that the dock shows no open app; launcher and dock hold apps that everybody knows ($apps).
# Behind it stands a window of our own with the wallpaper, so that no other window and no icon of the desktop is seen.
# For as long as it takes, the panels leave out what is the user's own: name, apps opened last, notifications, music, files
# in the search. A song of nobody plays without a sound (dev/song.ps1), unless the user has one on. The steps are read from
# dev/native.txt, or the file that -Steps names, one in a line; pictures go to target/dev/native, and to
# done.txt there what happened. First `dev/media.sh folder`, afterwards `dev/media.sh`. Nothing is typed or clicked once somebody uses the PC.
param([int]$Minutes=18, [string]$Steps="$PSScriptRoot\native.txt")
$t="$PSScriptRoot\..\target\dev"; $to="$t\native"; $o="$to\done.txt"; Remove-Item $o -EA 0
. "$PSScriptRoot\seen.ps1"; . "$PSScriptRoot\mine.ps1"; Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System;using System.Runtime.InteropServices;public static class Tn{[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern uint RegisterWindowMessage(string s);[DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);[DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int g,uint f);[DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);[DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int a,out int v,int n);public static bool Cloaked(IntPtr h){int v;return DwmGetWindowAttribute(h,14,out v,4)==0&&v!=0;}[DllImport("user32.dll")]public static extern IntPtr GetWindow(IntPtr h,uint c);[DllImport("user32.dll")]public static extern IntPtr GetTopWindow(IntPtr h);public static bool Tell(){return PostMessage((IntPtr)0xffff,RegisterWindowMessage("meniscus.changed"),IntPtr.Zero,IntPtr.Zero);}}'
function Say($s){ $s | Out-File $o -Append -Encoding ascii }
$until=(Get-Date).AddMinutes($Minutes); while(!(Alone) -or (Test-Path "$t\measuring")){ if((Get-Date) -gt $until){ Say 'in use'; Say 'over'; return }; Start-Sleep -m 500 }
New-Item -ItemType Directory "$t\measuring" -EA Stop | Out-Null
$conf="$env:LOCALAPPDATA\Meniscus\meniscus.json"; $utf=New-Object Text.UTF8Encoding $false
# Only these are changed, each in its place in the text, and put back as they were.
$want=[ordered]@{in_screen_shares='true';launcher_person='false';launcher_recent_row='false';launcher_most_used='false';search_files='false';toasts='false';switcher_this_screen='true';clock_panel='[true,true,true,true,true,true,false,false,true,true]'}
$style="$env:LOCALAPPDATA\Meniscus\style.json"; $styled=[IO.File]::ReadAllText($style,$utf)
$dir="$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"; $menu='Microsoft\Windows\Start Menu\Programs'
$files='{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}'
$apps='Chrome','Microsoft.Windows.Explorer',"$files\Steam\Steam.exe",'com.squirrel.Discord.Discord',"$files\VideoLAN\VLC\vlc.exe",'Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic','Microsoft.WindowsCalculator_8wekyb3d8bbwe!App','Microsoft.Paint_8wekyb3d8bbwe!App','Microsoft.WindowsCamera_8wekyb3d8bbwe!App','Microsoft.ScreenSketch_8wekyb3d8bbwe!App','Microsoft.WindowsTerminal_8wekyb3d8bbwe!App','Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App','Microsoft.WindowsStore_8wekyb3d8bbwe!App','windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel','{6D809377-6AF0-444B-8957-A3773F02200E}\7-Zip\7zFM.exe'
$known=@(Get-StartApps | % { $_.AppID }); $apps=@($apps | ? { $_ -in $known })
$dock=@("$env:ProgramData\$menu\Google Chrome.lnk",'meniscus:files',"$env:ProgramData\$menu\Steam\Steam.lnk","$env:ProgramData\$menu\VideoLAN\VLC media player.lnk",'shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App','shell:AppsFolder\Microsoft.Paint_8wekyb3d8bbwe!App','shell:AppsFolder\Microsoft.WindowsStore_8wekyb3d8bbwe!App' | ? { $_ -notmatch '^C:' -or (Test-Path $_) })
$want.launcher_pins=ConvertTo-Json $apps -Compress; $want.dock_kept=ConvertTo-Json $dock -Compress; $want.dock_order='[]'
$want.dock_dropped=ConvertTo-Json @(Get-ChildItem $dir -Filter *.lnk | % { $_.FullName }) -Compress
Copy-Item $conf "$t\native-before.json" -Force
$was=[ordered]@{}
function Put($all){ $x=[IO.File]::ReadAllText($conf,$utf); foreach($k in @($all.Keys)){ $re=New-Object Text.RegularExpressions.Regex "(`"$k`"\s*:\s*)(true|false|\d+|\[[^\]]*\])"; $v=$all[$k]; $x=$re.Replace($x,{param($m) $m.Groups[1].Value+$v}.GetNewClosure(),1) }; [IO.File]::WriteAllText($conf,$x,$utf); [void][Tn]::Tell(); Start-Sleep -m 900 }
$x=[IO.File]::ReadAllText($conf,$utf); foreach($k in $want.Keys){ if($x -match "`"$k`"\s*:\s*(true|false|\d+|\[[^\]]*\])"){ $was[$k]=$matches[1] } }
# Windows' own shortcuts, and never the desktop of the user: that one is closed only while it holds our windows.
function Desktop($key){ KD 0x5B; KD 0x11; Start-Sleep -m 30; Tap $key; Start-Sleep -m 30; KU 0x11; KU 0x5B; Mark; Start-Sleep -m 1500 }
function Look($to){ [IO.File]::WriteAllText($style,([IO.File]::ReadAllText($style,$utf) -replace '("theme"\s*:\s*)"\w+"',("`$1`"$to`"")),$utf); [void][Tn]::Tell(); Rest 900 }
$forms=@(); $film=$null; $song=$null; $new=$false; $mine=@(); $theirs=@()
try{
 if(!(Alone)){ throw 'in use' }; Desktop 0x44; $new=$true
 Put $want; Start-Sleep -m 1500
 $s=[Windows.Forms.Screen]::PrimaryScreen.Bounds
 $wall=[Drawing.Image]::FromFile("$env:APPDATA\Microsoft\Windows\Themes\TranscodedWallpaper"); $b=New-Object Drawing.Bitmap $s.Width,$s.Height
 $k=[Math]::Max($s.Width/$wall.Width,$s.Height/$wall.Height); $w=$wall.Width*$k; $h=$wall.Height*$k
 $g=[Drawing.Graphics]::FromImage($b); $g.InterpolationMode='HighQualityBicubic'; $g.PixelOffsetMode="HighQuality"; $g.DrawImage($wall,[Drawing.RectangleF]::new(($s.Width-$w)/2-3,($s.Height-$h)/2-2,$w+6,$h+4)); $g.Dispose(); $wall.Dispose()
 # Two of them: a window that fills the screen would send the dock away.
 foreach($r in (New-Object Drawing.Rectangle 0,0,$s.Width,600),(New-Object Drawing.Rectangle 0,600,$s.Width,($s.Height-600))){
  $f=New-Object Windows.Forms.Form -Property @{FormBorderStyle='None';StartPosition='Manual';ShowInTaskbar=$false;Bounds=$r;BackgroundImage=$b.Clone($r,$b.PixelFormat);BackgroundImageLayout='None'}
  $f.TopMost=$true; $f.Show(); $f.TopMost=$false; $forms+=$f }
 # Whose window lies above ours on this screen, other than Meniscus: nothing is filmed or photographed then.
 function Strange{ $h=[Tn]::GetTopWindow([IntPtr]::Zero); $own=@($forms | % { $_.Handle }); $left=$own.Count
  while($h -ne [IntPtr]::Zero -and $left){ if($h -in $own){ $left-- }elseif([S]::IsWindowVisible($h) -and ![S]::IsIconic($h) -and ![Tn]::Cloaked($h)){ $r=New-Object S+R; [void][S]::GetWindowRect($h,[ref]$r); $id=[uint32]0; [void][S]::GetWindowThreadProcessId($h,[ref]$id)
    if([Math]::Min($r.r,$s.Width) -gt [Math]::Max($r.l,0) -and [Math]::Min($r.b,$s.Height) -gt [Math]::Max($r.t,0) -and (Get-Process -Id $id).Name -ne "Meniscus"){ return [S]::Class($h) } }; $h=[Tn]::GetWindow($h,2) }; if($left){ "ours are gone" } }
 function Cover{ foreach($f in $forms){ $f.TopMost=$true; $f.TopMost=$false } }
 function Rest($ms){ $q=[Diagnostics.Stopwatch]::StartNew(); while($q.ElapsedMilliseconds -lt $ms){ [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 8 } }
 # From where the pointer is, slowly out and slowly in.
 function Glide($x,$y,$ms){ $a=[Windows.Forms.Cursor]::Position; $q=[Diagnostics.Stopwatch]::StartNew(); do{ $p=[Math]::Min(1,$q.ElapsedMilliseconds/$ms); $e=$p*$p*(3-2*$p); PointAt ([int]($a.X+($x-$a.X)*$e)) ([int]($a.Y+($y-$a.Y)*$e)); [Windows.Forms.Application]::DoEvents(); Start-Sleep -m 5 }while($p -lt 1) }
 Rest 600; Click 1500 200; Mark; Rest 300
 foreach($line in Get-Content $Steps){
  if(!$line.Trim() -or $line[0] -eq '#'){ continue }
  $p=$line.Trim() -split '\s+',2; $a=if($p.Count -gt 1){$p[1]}else{''}; $n=$a -split '\s+'
  if($p[0] -in 'click','right','glide','drag','wheel','key','keys','down','win','type','point' -and !(Alone)){ Say "somebody is back before: $line"; break }
  if(($film -or $p[0] -in 'shot','film') -and ($x=Strange)){ Say "left out, not ours above: $x, before: $line"; if($film){ $spoilt=$true }else{ Cover; Rest 300; if(Strange){ continue } } }
  switch($p[0]){
   'cover'{ Cover; Click 1500 200; Mark; Rest 300 }
   'rest'{ Rest ([int]$a) }
   'shot'{ $xy=if($n.Count -ge 5){$n[1..4]}else{0,0,$s.Width,$s.Height}; Shot "native\$($n[0])" $xy[0] $xy[1] $xy[2] $xy[3]; Say "shot $($n[0])" }
   'point'{ PointAt $n[0] $n[1]; Mark }
   'click'{ Click $n[0] $n[1]; Mark }
   'right'{ Click $n[0] $n[1] -Right; Mark }
   'glide'{ Glide ([int]$n[0]) ([int]$n[1]) ([int]$n[2]); Mark }
   'drag'{ PointAt $n[0] $n[1]; Down; Start-Sleep -m 60; Glide ([int]$n[2]) ([int]$n[3]) ([int]$n[4]); Up; Mark }
   'wheel'{ [S]::mouse_event(0x800,0,0,[int]$a,[UIntPtr]::Zero); Mark }
   'keys'{ foreach($k in $n){ KD ([Convert]::ToInt32($k,16)); Start-Sleep -m 30 }; [array]::Reverse($n); foreach($k in $n){ KU ([Convert]::ToInt32($k,16)); Start-Sleep -m 20 }; Mark }
   'down'{ $held=[Convert]::ToInt32($a,16); KD $held; Mark }
   'up'{ KU ([Convert]::ToInt32($a,16)); $held=0; Mark }
   'look'{ Look $a }
   # One more setting for as long as this takes: its name and its value.
   'set'{ if(!$was.Contains($n[0]) -and [IO.File]::ReadAllText($conf,$utf) -match "`"$($n[0])`"\s*:\s*(true|false|\d+|\[[^\]]*\])"){ $was[$n[0]]=$matches[1] }; Put ([ordered]@{$n[0]=$n[1]}) }
   'song'{ if(!$song){ $song=Start-Process powershell.exe -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',"`"$PSScriptRoot\song.ps1`"" -WindowStyle Hidden -PassThru; Rest 3500; if($song.HasExited){ Say 'somebody listens to music: ours is left out' }else{ Put ([ordered]@{clock_panel='[true,true,true,true,true,true,true,false,true,true]'}) } } }
   'win'{ Tap 0x5B; Mark }
   'key'{ Tap ([Convert]::ToInt32($a,16)); Mark }
   'type'{ foreach($c in $a.ToCharArray()){ $v=if($c -eq '.'){0xBE}else{[int][char]([string]$c).ToUpper()}; Tap $v 20; Rest 75 }; Mark }
   'run'{ $e="$env:USERPROFILE\Meniscus\Meniscus.exe"; $theirs=@('Files','Tasks','Note','Settings','View','Play' | % { [S]::All("meniscus.$_") } | ? { [S]::IsWindowVisible($_) }); Start-Process $e $a; Rest 1500 }
   'place'{ $c="meniscus.$($n[0])"; $top=[S]::All($c) | ? { [S]::IsWindowVisible($_) -and $_ -notin $theirs } | select -First 1; if($top){ [void][Tn]::SetWindowPos($top,[IntPtr]::Zero,$n[1],$n[2],$n[3],$n[4],0x40); $mine+=$top; Say "placed $c $([S]::Text($top).Length)" }else{ Say "no $c" } }
   'close'{ foreach($h in $mine){ [void][S]::PostMessage($h,0x10,[IntPtr]::Zero,[IntPtr]::Zero) }; $mine=@(); Rest 500 }
   'film'{ $spoilt=$false; $last="$to\$($n[0]).mkv"; $film=New-Object Diagnostics.Process; $film.StartInfo.FileName='ffmpeg'; $film.StartInfo.UseShellExecute=$false; $film.StartInfo.RedirectStandardInput=$true; $film.StartInfo.Arguments="-v error -y -f gdigrab -draw_mouse 0 -framerate 60 -offset_x $($n[1]) -offset_y $($n[2]) -video_size $($n[3])x$($n[4]) -i desktop -c:v libx264rgb -preset ultrafast -qp 0 `"$to\$($n[0]).mkv`""; [void]$film.Start(); Rest 700 }
   'cut'{ if($film){ $film.StandardInput.Write('q'); $film.StandardInput.Flush(); [void]$film.WaitForExit(6000); Say "film ended $($film.HasExited)"; $film=$null; if($spoilt){ Remove-Item $last; Say "film thrown away" } } }
  } }
}catch{ Say "wrong: $_" }finally{
 if($held){ KU $held }
 if($song -and !$song.HasExited){ Stop-Process -Id $song.Id }
 if($film -and !$film.HasExited){ $film.StandardInput.Write('q'); $film.StandardInput.Flush(); if(!$film.WaitForExit(4000)){ $film.Kill() } }
 foreach($h in $mine){ [void][S]::PostMessage($h,0x10,[IntPtr]::Zero,[IntPtr]::Zero) }
 $here=$new -and $forms.Count -and !(@($forms | ? { [Tn]::Cloaked($_.Handle) }).Count)
 foreach($f in $forms){ $f.Close() }
 if($here){ Desktop 0x73; Say 'desktop closed' }elseif($new){ Say 'the new desktop is left' }
 [IO.File]::WriteAllText($style,$styled,$utf)
 Put $was
 $x=[IO.File]::ReadAllText($conf,$utf); $ok=$true; foreach($k in $was.Keys){ $ok=$ok -and ($x -match "`"$k`"\s*:\s*(true|false|\d+|\[[^\]]*\])") -and $matches[1] -eq $was[$k] }
 Say "settings back: $ok ($($was.Count) of $($want.Count) were there)"
 Remove-Item "$t\measuring" -EA 0; Say 'over'
}
