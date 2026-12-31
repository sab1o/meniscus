# Makes small H.265 films and the pictures ffmpeg sees in them, for the ignored tests of player/hevc.rs.   bash dev/hevc.sh
set -e; cd "$(dirname "$0")/.."; to=target/dev/hevc/films; mkdir -p $to
make() { # name, size, pictures, sample format, x265 settings
    ffmpeg -y -loglevel error -f lavfi -i "testsrc2=size=$2:rate=30,noise=alls=12:allf=t" -frames:v $3 -pix_fmt $4 -c:v libx265 -tag:v hvc1 -x265-params "log-level=error:$5" $to/$1.mp4
    ffmpeg -y -loglevel error -i $to/$1.mp4 -fps_mode passthrough -f rawvideo -pix_fmt $([ $4 = yuv420p ] && echo nv12 || echo p010le) $to/$1.raw
}
make plain 640x360 60 yuv420p "keyint=20:bframes=0" &
make both 1280x720 60 yuv420p "keyint=24:bframes=4:b-pyramid=1:ref=4:weightb=1" &
make open 854x480 70 yuv420p "keyint=16:open-gop=1:bframes=3" &
make deep 1920x1080 60 yuv420p10le "keyint=30:bframes=4:ref=5" &
make lists 640x480 40 yuv420p10le "scaling-list=default:slices=4:tskip=1:amp=1:rect=1" &
make drone 3840x2160 12 yuv420p10le "keyint=30:bframes=0:ref=1:preset=ultrafast" &
wait
