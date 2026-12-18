#!/usr/bin/env bash
# Bibliotheques musl de base (Alpine 3.20) : chargeur, libc, libstdc++, libgcc,
# zlib, zstd, jansson, et GNU binutils (ld) pour lier du Rust sans gcc.
# Chaque archive est verifiee contre une somme SHA-256 epinglee ICI : un
# changement en amont fait echouer la preparation au lieu de passer en silence.
#   prepare_base.sh DOSSIER_SORTIE
set -euo pipefail
OUT=${1:?usage: prepare_base.sh DOSSIER_SORTIE}
CACHE=${BO_RUNTIMES_CACHE:-$HOME/.local/share/bouchaud-lab/runtimes}
B=https://dl-cdn.alpinelinux.org/alpine/v3.20/main/x86_64
mkdir -p "$CACHE" "$OUT"
while read -r somme fichier; do
  [ -f "$CACHE/$fichier" ] || curl -sSL -o "$CACHE/$fichier" "$B/$fichier"
  echo "$somme  $CACHE/$fichier" | sha256sum -c --quiet - || { echo "SOMME_INCORRECTE $fichier" >&2; exit 1; }
  tar -xzf "$CACHE/$fichier" -C "$OUT" --exclude='.PKGINFO' --exclude='.SIGN*' --exclude='.post-*' --exclude='.pre-*' 2>/dev/null || true
  echo "OK $fichier"
done <<'SOMMES'
b255cdcf4f64eb301f4dbd40d1fbdc0fcb021613b3f0d124a41eeff62e2bc7d8  musl-1.2.5-r4.apk
af0fe894ef5051116e321bf4753a10fffa85abc2b71f30b2e949467775421ace  libstdc++-13.2.1_git20240309-r1.apk
f348d99e10b5267566afe6f80861661b08cb5aa43a6d4d1c8f1792b5001d0995  libgcc-13.2.1_git20240309-r1.apk
39c506b74e5bf4b693179d0aefd10b161278063261ffdaa8fe704d075c64429b  zlib-1.3.2-r0.apk
95ff0ecfed3ca185bf7e04f15abc36b6c23d5645b0b8d1f7ab56e4bee425ec64  binutils-2.42-r1.apk
475260d29922e9de90cfc31a2dff36b43d89d54adf6328d8d445bedf362a71e7  jansson-2.14-r4.apk
69793fd27f1b83c4ab1b31e02bc3f8b5a6d4f9c3508aece8a259f475e196c475  zstd-libs-1.5.6-r0.apk
SOMMES

# libstdc++/libgcc recentes (Alpine edge) : Node 26 utilise des symboles de
# libstdc++ 15 (std::filesystem). Extraites APRES les precedentes, elles les
# remplacent. Les archives d'edge disparaissent a la mise a jour : le cache les garde.
B=https://dl-cdn.alpinelinux.org/alpine/edge/main/x86_64
while read -r somme fichier; do
  [ -f "$CACHE/$fichier" ] || curl -sSL -o "$CACHE/$fichier" "$B/$fichier"
  echo "$somme  $CACHE/$fichier" | sha256sum -c --quiet - || { echo "SOMME_INCORRECTE $fichier" >&2; exit 1; }
  tar -xzf "$CACHE/$fichier" -C "$OUT" --exclude='.PKGINFO' --exclude='.SIGN*' --exclude='.post-*' --exclude='.pre-*' 2>/dev/null || true
  echo "OK $fichier"
done <<'SOMMES'
adfebfc0c4b80c293be8cc802a7fb73d7f5854f01b47ff1f40282d18f255b357  libstdc++-15.2.0-r9.apk
01c9609197de10519ceb204a09d1efa54baad145f65bf00ba0908086692ca3fe  libgcc-15.2.0-r9.apk
SOMMES
