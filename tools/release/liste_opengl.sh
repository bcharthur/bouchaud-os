#!/usr/bin/env bash
# Refait userland/apps/bopkg/opengl.liste : Mesa et ses dependances que
# prepare_glibc.sh ne met pas deja dans l'image. A lancer sur Debian 13 ;
# versions et empreintes viennent d'apt, qui verifie les signatures.
set -euo pipefail
cd "$(dirname "$0")/../.."
paquets=(libgl1-mesa-dri libglx-mesa0 libegl-mesa0 libgles2 mesa-libgallium libgbm1 libllvm19 libz3-4
  libedit2 libtinfo6 libxml2 libicu76 liblzma5 libzstd1 libelf1t64 libsensors5
  libvulkan1 mesa-vulkan-drivers libdisplay-info2
  libdrm-amdgpu1 libdrm-intel1 libpciaccess0 libwayland-server0
  libxcb-dri3-0 libxcb-present0 libxcb-sync1 libxcb-glx0 libxshmfence1)
liste=userland/apps/bopkg/opengl.liste
grep '^#' "$liste" > "$liste.neuf"
for p in "${paquets[@]}"; do
  v=$(apt-cache policy "$p/stable" | sed -n 's/^ *Candidate: //p')
  apt-cache show "$p=$v" | awk '
    /^SHA256:/ { h = $2 } /^Filename:/ { f = $2 }
    END { b = f ~ /^pool\/updates/ ? "http://security.debian.org/debian-security/" : "http://deb.debian.org/debian/"
          if (!h || !f) exit 1; print h, b f }' >> "$liste.neuf"
done
mv "$liste.neuf" "$liste"
