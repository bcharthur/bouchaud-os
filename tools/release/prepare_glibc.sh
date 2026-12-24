#!/usr/bin/env bash
# Bibliotheques Debian attendues par un programme Linux ordinaire (ou une
# AppImage, qui ne les embarque pas) : C, C++, X11, polices, son, D-Bus.
#   tools/release/prepare_glibc.sh DOSSIER   puis BOUCHAUD_GLIBC=DOSSIER
# Les paquets viennent d'apt, qui en verifie la signature ; aucun n'est modifie.
set -euo pipefail
sortie=${1:?dossier}
paquets=(libc6 libgcc-s1 libatomic1 libstdc++6 zlib1g
  libx11-6 libx11-xcb1 libxcb1 libxcb-render0 libxcb-shm0 libxcb-randr0 libxcb-xfixes0 libxcb-shape0
  libxau6 libxdmcp6 libxext6 libxrender1 libxrandr2 libxi6 libxcursor1 libxfixes3 libxinerama1 libxss1
  libxtst6 libxv1 libxxf86vm1 libxcomposite1 libxdamage1 libsm6 libice6 libuuid1 libbsd0 libmd0 libxkbcommon0
  libfontconfig1 libfreetype6 libexpat1 libpng16-16t64 libbrotli1 libbz2-1.0
  libdbus-1-3 libsystemd0 libcap2 libglib2.0-0t64 libmount1 libblkid1 libselinux1 libpcre2-8-0 libffi8 libasound2t64
  libgl1 libglx0 libegl1 libglvnd0 libopengl0 libdrm2 libwayland-client0 libcom-err2 libgpg-error0
  libass9 libdav1d7 libfribidi0 libharfbuzz0b libgraphite2-3 libunibreak6)
tmp=$(mktemp -d); trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp/debs" "$tmp/arbre"
(cd "$tmp/debs" && apt-get -qq download "${paquets[@]}")
# VirtualGL (licence wxWindows) : OpenGL par la carte sous un serveur X sans carte.
# Debian ne l'a pas ; publication officielle, figee par empreinte.
vgl=virtualgl_3.1.5_amd64.deb
curl -fsSL -o "$tmp/debs/$vgl" "https://github.com/VirtualGL/virtualgl/releases/download/3.1.5/$vgl"
echo "df3f7788ce41b182a47c0d298e5cd6d2d63579522cb41825970b7726e825485e  $tmp/debs/$vgl" | sha256sum -c --quiet
for d in "$tmp"/debs/*.deb; do dpkg-deb -x "$d" "$tmp/arbre"; done
L=lib/x86_64-linux-gnu
rm -rf -- "$sortie/lib" "$sortie/lib64"
mkdir -p "$sortie/$L" "$sortie/lib64" "$tmp/arbre/$L" "$tmp/arbre/usr/$L"
# Le nom que cherche l'editeur de liens (SONAME), et lui seul.
find "$tmp/arbre/$L" "$tmp/arbre/usr/$L" -maxdepth 1 -name '*.so*' -type f | while read -r f; do
  nom=$(readelf -d "$f" 2>/dev/null | sed -n 's/.*SONAME.*\[\(.*\)\]/\1/p')
  [ -z "$nom" ] || install -m 755 "$f" "$sortie/$L/$nom"
done
for n in libdlfaker.so libvglfaker.so; do install -m 755 "$tmp/arbre/usr/lib/$n" "$sortie/$L/$n"; done
# L'editeur de liens est au bout d'un lien, au chemin fixe par l'ABI.
mv "$sortie/$L/ld-linux-x86-64.so.2" "$sortie/lib64/ld-linux-x86-64.so.2"
# Tout ce qui est demande doit etre fourni.
for f in "$sortie/$L"/*; do readelf -d "$f" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p'; done | sort -u | while read -r n; do
  [ -e "$sortie/$L/$n" ] || [ -e "$sortie/lib64/$n" ] || { echo "PREPARE_GLIBC manque $n" >&2; exit 1; }
done
# Les textes de licence suivent les bibliotheques.
rm -rf -- "$sortie/licences"; mkdir -p "$sortie/licences"
for d in "$tmp"/arbre/usr/share/doc/*/; do
  p=$(basename "$d")
  for t in copyright LICENSE.txt; do [ ! -f "$d$t" ] || cp -L "$d$t" "$sortie/licences/$p.txt"; done
done
[ -f "$sortie/licences/virtualgl-3.1.5.txt" ] && [ -f "$sortie/licences/libc6.txt" ] || { echo "PREPARE_GLIBC licences absentes" >&2; exit 1; }
(cd "$tmp/debs" && printf '%s\n' *.deb) > "$sortie/paquets.txt"
echo "PREPARE_GLIBC paquets=$(wc -l < "$sortie/paquets.txt") kio=$(du -sk "$sortie" | cut -f1)"
