# The pictures of the README, new: `media/`. Everything in them is made up. MENISCUS_FOLDER: a folder to show in Files.
set -e; cd "$(dirname "$0")/.."; . dev/env.sh; build
x=$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/Meniscus.exe; at=$S/media/shown; mkdir -p "$at"
$x --theme dark --shots "$at" > /dev/null; $x --theme dark --shots "$S/media/tasks" > /dev/null
gif() { ffmpeg -v error -y -framerate 30 -i "$at/$1-%03d.png" -vf "crop=$2,scale=$3:-1:flags=lanczos,fps=25,split[a][b];[a]palettegen=max_colors=224:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" "media/$4.gif"; }
gif start 1000:760:220:320 800 launcher & gif now 620:1080:520:0 420 control-center & wait
ffmpeg -v error -y -i "$at/launcher.png" -vf crop=1440:900:0:180 media/desktop.png
[ -z "${MENISCUS_FOLDER:-}" ] || cp "$at/files.png" media/files.png
cp "$S/media/tasks/t-performance.png" media/tasks.png
ls -la media
