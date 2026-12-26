# The pictures of the README, real ones: `dev/media.sh folder` makes the folder that Files shows, dev/native.ps1 takes
# the pictures and films while nobody uses the PC, then `dev/media.sh` cuts them to `media/` and takes the folder away.
# Look at each of them before: they are of a real screen.
set -e; cd "$(dirname "$0")/.."
P="/c/Users/Public/Documents/Weekend project"
if [ "$1" = folder ]; then
  mkdir -p "$P"/{Drafts,Photos,Sketches}; W=/c/Windows/Web; n=0; names=(Evening Morning Coast Forest Lake Hills)
  for f in Wallpaper/ThemeA/img20 Wallpaper/ThemeB/img25 Wallpaper/ThemeC/img29 Wallpaper/ThemeD/img33 Wallpaper/Spotlight/img50 Screen/img103; do ffmpeg -v error -y -i $W/$f.jpg -vf scale=1600:-2 "$P/${names[$n]}.jpg"; n=$((n+1)); done
  cp "$P/Lake.jpg" "$P/Photos/Lake 2.jpg"; cp "$P/Coast.jpg" "$P/Photos/Coast 2.jpg"
  printf '# Weekend project\n\n- Sort the photos\n- Paint the shelf\n- Try the new recipe\n' > "$P/Plan.md"; echo 'Paint, two brushes, sandpaper, screws.' > "$P/Shopping.txt"; echo 'Ideas for later.' > "$P/Ideas.md"
  echo 'A first try.' > "$P/Drafts/First.txt"; echo 'Three boards.' > "$P/Sketches/Shelf.txt"
  cd "$P"; /c/Windows/System32/tar.exe -a -cf Photos.zip Photos; exit
fi
at=target/dev/native
# Both films are cut to the same size, so that they stand side by side: the lower 760 rows of 1000 columns.
gif() { ffmpeg -v error -y -ss 1.2 -i $at/$1.mkv -vf "crop=1000:760:0:320,scale=800:-1:flags=lanczos,fps=25,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle" media/$2.gif; }
gif a launcher & one=$!; gif b control-center & two=$!; wait $one; wait $two
cp $at/2-launcher.png media/desktop.png
for p in 3-files:files 4-tasks:tasks 6-menu:menu; do ffmpeg -v error -y -i $at/${p%:*}.png -vf crop=1200:860:360:40 media/${p#*:}.png; done
rm -r "$P"; ls -la media
