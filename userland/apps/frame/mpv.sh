#!/usr/bin/env bash
# mpv.sh DOSSIER -> DOSSIER/libmpv.so.2 et DOSSIER/licences-mpv
# Le decodeur video des fonds : libmpv et FFmpeg sous LGPL, sans son, sans
# affichage, sans reseau, et seulement les formats que frame-rust accepte.
set -euo pipefail
ici=$(cd "$(dirname "$0")" && pwd); sortie=$(mkdir -p "$1" && cd "$1" && pwd)
cache=${FRAME_CACHE:-$HOME/.cache/bouchaud-frame}/mpv; mkdir -p "$cache"
prend() { # nom adresse sha256
  [ -f "$cache/$1" ] || curl -fsSL -o "$cache/$1" "$2"
  echo "$3  $cache/$1" | sha256sum -c --quiet
}
prend ffmpeg.tar.xz https://ffmpeg.org/releases/ffmpeg-7.1.1.tar.xz 733984395e0dbbe5c046abda2dc49a5544e7e0e1e2366bba849222ae9e3a03b1
prend mpv.tar.gz https://github.com/mpv-player/mpv/archive/refs/tags/v0.40.0.tar.gz 10a0f4654f62140a6dd4d380dcf0bbdbdcf6e697556863dc499c296182f081a3
prend libplacebo.tar.gz https://github.com/haasn/libplacebo/archive/refs/tags/v7.349.0.tar.gz 627e32439a0b3d2b90368ead7e919f470ee7446c87cc0f7841bbe319b23aa8b1
docker run --rm -v "$cache":/sources:ro -v "$ici/portage":/portage:ro -v "$sortie":/sortie debian:13 bash -euc '
apt-get update -qq
apt-get install -y -qq --no-install-recommends gcc g++ nasm make meson ninja-build patch pkg-config xz-utils python3-jinja2 \
  python3-glad libass-dev libdav1d-dev zlib1g-dev libfast-float-dev libvulkan-dev >/dev/null 2>&1
mkdir /b; cd /b; for a in ffmpeg.tar.xz mpv.tar.gz libplacebo.tar.gz; do tar xf /sources/$a; done
export PKG_CONFIG_PATH=/p/lib/pkgconfig CFLAGS="-O2 -fPIC -ffunction-sections -fdata-sections" CXXFLAGS="-O2 -fPIC -ffunction-sections -fdata-sections"
cd /b/ffmpeg-*; ./configure --prefix=/p --enable-pic --disable-shared --enable-static --disable-programs --disable-doc \
  --disable-autodetect --enable-zlib --enable-libdav1d --disable-network --disable-everything --disable-debug --enable-swscale \
  --enable-demuxer=mov,matroska,avi,asf,gif,image_jpeg_pipe,image_png_pipe,image_webp_pipe,image_bmp_pipe,mpegts,m4v \
  --enable-decoder=h264,hevc,vp8,vp9,libdav1d,mpeg4,mpeg2video,wmv1,wmv2,wmv3,vc1,msmpeg4v3,mjpeg,gif,png,webp,bmp,aac \
  --enable-parser=h264,hevc,vp8,vp9,av1,mpeg4video,mpegvideo,vc1,mjpeg,png,gif,webp,bmp,aac \
  --enable-bsf=vp9_superframe_split,extract_extradata,av1_frame_split --enable-protocol=file,pipe \
  --enable-filter=scale,format,null,copy,buffer,buffersink,abuffer,abuffersink,anull,aformat,aresample \
  --enable-encoder=mjpeg,png --enable-muxer=image2 >/dev/null || { tail -20 ffbuild/config.log; exit 1; }
make -j$(nproc) >/dev/null 2>&1 || { make 2>&1 | tail; exit 1; }; make install >/dev/null
cd /b/libplacebo-*; meson setup o --prefix=/p --libdir=lib --default-library=static --buildtype=release -Dvulkan=disabled -Dopengl=disabled \
  -Dd3d11=disabled -Dglslang=disabled -Dshaderc=disabled -Dlcms=disabled -Ddovi=disabled -Dlibdovi=disabled -Dunwind=disabled \
  -Dxxhash=disabled -Ddemos=false -Dtests=false >/dev/null || { tail -30 o/meson-logs/meson-log.txt; exit 1; }
ninja -C o install >/dev/null || { ninja -C o | tail -30; exit 1; }
# Un seul fichier de libplacebo est en C++ : sa bibliotheque est liee avec.
sed -i "s/^Libs:.*/& -l:libstdc++.a/" /p/lib/pkgconfig/libplacebo.pc
# Les plans YUV tels quels : la carte les convertit, plus vite et plus finement.
cd /b/mpv-*; patch -p1 -s < /portage/mpv-plans.patch; meson setup o --prefix=/p --libdir=lib --buildtype=release --auto-features=disabled -Dgpl=false -Dlibmpv=true -Dgl=disabled -Dcplayer=false \
  -Dc_link_args="-static-libgcc -Wl,-z,defs,--gc-sections,--exclude-libs,ALL" >/dev/null || { tail -40 o/meson-logs/meson-log.txt; exit 1; }
ninja -C o install >/dev/null || { ninja -C o | tail -30; exit 1; }
strip --strip-unneeded -o /sortie/libmpv.so.2 /p/lib/libmpv.so.2
mkdir -p /sortie/licences-mpv
cp /b/ffmpeg-*/COPYING.LGPLv2.1 /sortie/licences-mpv/FFmpeg-LGPL-2.1.txt
cp /b/mpv-*/LICENSE.LGPL /sortie/licences-mpv/mpv-LGPL-2.1.txt
cp /b/mpv-*/Copyright /sortie/licences-mpv/mpv-Copyright.txt
cp /b/libplacebo-*/LICENSE /sortie/licences-mpv/libplacebo-LGPL-2.1.txt
objdump -p /sortie/libmpv.so.2 | grep NEEDED; ls -la /sortie/libmpv.so.2
chown -R '"$(id -u):$(id -g)"' /sortie'
