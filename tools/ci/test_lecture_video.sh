#!/usr/bin/env bash
# Teste le contenu reel des volumes Alpine reunis, sans ecrire dans les stages.
# test_lecture_video.sh OUTILS IDE RUST CHARGEUR_MUSL
set -euo pipefail
outils=$(realpath "${1:?stage outils}")
ide=$(realpath "${2:?stage IDE}")
rust=$(realpath "${3:?stage Rust}")
musl=$(realpath "${4:?chargeur musl}")
travail=$(mktemp -d)
trap 'rm -rf "$travail"' EXIT
mkdir "$travail"/{upper,work,root}
export outils ide rust musl travail
timeout 30 unshare -rmn sh -eu <<'LAB'
cd "$travail"
mount -t overlay o -o "lowerdir=$outils:$ide:$rust,upperdir=$travail/upper,workdir=$travail/work" root
mkdir -p root/tmp root/dev root/lib
mount -t tmpfs t root/tmp
mount --rbind /dev root/dev
cp "$musl" root/lib/ld-musl-x86_64.so.1
export DISPLAY=:0 SDL_VIDEODRIVER=x11 SDL_AUDIODRIVER=dummy HOME=/tmp
chroot root /bin/sh -eu <<'SONDE'
export PATH=/usr/bin:/bin
Xvfb :0 -screen 0 640x480x24 -nolisten tcp -ac -nolock &
x=$!
trap 'kill "$x" || true' EXIT
/bin/busybox sleep 1
kill -0 "$x"
ffmpeg -v error -f lavfi -i testsrc=size=320x240:rate=25 -t 2 -c:v mpeg4 /tmp/clip.mp4
test "$(ffprobe -v error -show_entries stream=nb_frames -of csv=p=0 /tmp/clip.mp4)" = 50
ffmplay -v error -autoexit -an /tmp/clip.mp4 2>/tmp/diagnostic || { /bin/busybox cat /tmp/diagnostic; exit 1; }
if test -s /tmp/diagnostic; then /bin/busybox cat /tmp/diagnostic; exit 1; fi
echo LECTURE_VIDEO_OK
SONDE
LAB
