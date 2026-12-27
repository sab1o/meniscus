# The pictures of the README, real ones: `dev/media.sh folder` makes the folder that Files shows, dev/native.ps1 takes
# the pictures and films while nobody uses the PC, then `dev/media.sh` cuts them to `media/` and takes the folder away.
# Look at each of them before: they are of a real screen.
set -e; cd "$(dirname "$0")/.."
P="/c/Users/Public/Documents/Weekend project"
if [ "$1" = folder ]; then
  mkdir -p "$P"/{Drafts,Photos,Sketches} target/dev/native; N=$PWD/target/dev/native; W=/c/Windows/Web; n=0; names=(Dusk Noon Treeline Morning Dunes Ribbons Bloom Glow)
  for f in Screen/img102 Wallpaper/ThemeC/img28 Wallpaper/ThemeC/img29 Wallpaper/ThemeC/img30 Wallpaper/ThemeC/img31 Wallpaper/ThemeB/img25 Wallpaper/ThemeD/img34 Wallpaper/ThemeA/img20; do ffmpeg -v error -y -i $W/$f.jpg -vf scale=1600:-2 -q:v 3 "$P/${names[$n]}.jpg"; n=$((n+1)); done
  cp "$P"/{Dusk,Noon,Morning}.jpg "$P/Photos/"
  printf '# Weekend project\n\n- Sort the photos\n- Paint the shelf\n- Try the new recipe\n' > "$P/Plan.md"; printf 'Shelf\n\n3 boards, 80 cm\n6 brackets\nSandpaper, fine\nPaint, two brushes\n\nPicnic\n\nBread, cheese, apples\nA blanket\nThe good thermos\n' > "$P/Shopping.txt"; echo 'Ideas for later.' > "$P/Ideas.md"
  echo 'A first try.' > "$P/Drafts/First.txt"; echo 'Three boards.' > "$P/Sketches/Shelf.txt"
  # A film for the player, slowly along the lake, and the song that dev/song.ps1 plays: a picture without a sound.
  ffmpeg -v error -y -loop 1 -i $W/Wallpaper/ThemeC/img28.jpg -t 40 -r 30 -vf "scale=2400:-2,crop=1920:1080:(iw-1920)*t/40:(ih-1080)/2" -c:v libx264 -pix_fmt yuv420p "$P/Along the shore.mp4"
  ffmpeg -v error -y -f lavfi -i color=black:s=320x240:r=5:d=214 -c:v libx264 -pix_fmt yuv420p "$N/song.mp4"
  ffmpeg -v error -y -i $W/Wallpaper/ThemeC/img30.jpg -vf crop=ih:ih,scale=600:600 "$N/cover.jpg"
  cd "$P"; /c/Windows/System32/tar.exe -a -cf Photos.zip Photos; exit
fi
at=target/dev/native; mkdir -p media
# Round and clear corners, so that a picture lies on a light page as well as on a dark one: what is seen of a pixel, by how far it is
# from the middle of its corner.
round() { echo "geq=lum='255*clip($1+0.5-hypot(max(max($1-X-0.5,X+0.5-W+$1),0),max(max($1-Y-0.5,Y+0.5-H+$1),0)),0,1)'"; }
for s in 1920x1080 1260x840 1260x820 1200x800 1200x520 960x640 480x990; do ffmpeg -v error -y -f lavfi -i "color=black:s=$s:r=1,format=gray,$(round 18)" -frames:v 1 $at/mask-$s.png & done; wait
# still <from> <to> <part, w:h:x:y> <size, WxH>
still() { ffmpeg -v error -y -i $at/$1.png -i $at/mask-$4.png -filter_complex "[0]crop=$3,scale=${4/x/:}:flags=lanczos,format=rgba[a];[1]format=gray[m];[a][m]alphamerge" -frames:v 1 -c:v libwebp -quality 95 -compression_level 6 media/$2.webp; }
# film <from> <to> <part> <size> <first second> <last> <pictures a second>: begins and ends at rest, so that it goes round without a jump
film() { ffmpeg -v error -y -ss $5 -to $6 -i $at/$1.mkv -loop 1 -i $at/mask-$4.png -filter_complex "[0]crop=$3,scale=${4/x/:}:flags=lanczos,fps=$7,format=rgba[a];[1]format=gray,fps=$7[m];[a][m]alphamerge=shortest=1,format=yuva420p" -c:v libwebp_anim -quality 88 -compression_level 4 -loop 0 -an media/$2.webp; }
still desk-dark desktop-dark 1920:1080:0:0 1920x1080 & still desk-light desktop-light 1920:1080:0:0 1920x1080 &
still tasks tasks 1260:840:330:50 1260x840 &
for p in s2-emoji:notepad:960:640:480:110 play:player:960:640:480:190 edit:edit:960:640:480:200 replay:replay:960:640:480:200; do IFS=: read a b w h x y <<< "$p"; still $a $b $w:$h:$x:$y 960x640 & done
# The real clipboard is nobody else's business: its panel comes from `Meniscus.exe --shots`, with made-up entries, and is laid over a real desktop.
still clipboard clipboard 480:990:1440:90 480x990 & wait
film start start 1200:800:0:0 1200x800 1.0 8.3 60 & film dock dock 1200:520:0:0 1200x520 0.7 6.7 60 &
film control control-center 480:990:0:0 480x990 0.7 9.2 60 & film switch switcher 1260:820:0:0 1260x820 0.9 7.1 60 & film menu files 1260:840:0:0 1260x840 1.0 6.9 60 & wait
[ ! -d "$P" ] || rm -r "$P"
