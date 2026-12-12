#!/usr/bin/env bash
# Git local pour le banc de compilation. Pas de transport distant ni de cle.
#   prepare_git.sh CHEMIN_BOPKG RACINE_NEUVE
set -euo pipefail
bopkg=${1:?bopkg musl avec vérification APK v2}
out=${2:?répertoire de destination neuf}
cache=${BO_RUNTIMES_CACHE:-$HOME/.cache/bouchaud-git}
base=https://dl-cdn.alpinelinux.org/alpine/v3.20/main/x86_64
mkdir -p "$cache"
mkdir -- "$out"
tmp=$(mktemp -d "$cache/.git-apk.XXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
while read -r sha nom; do
  if [[ ! -f "$cache/$nom" ]]; then
    curl -fsSL --proto '=https' --proto-redir '=https' --max-time 120 -o "$tmp/$nom" "$base/$nom"
    echo "$sha  $tmp/$nom" | sha256sum -c --quiet -
    mv "$tmp/$nom" "$cache/$nom"
  fi
  echo "$sha  $cache/$nom" | sha256sum -c --quiet -
  BOPKG_ETAT="$tmp/etat" BOPKG_RACINE="$out" "$bopkg" install-file "$cache/$nom"
done <<'PAQUETS'
122e6d618ccc3dee2f44a9f8d4fb097a25286abeb1bb11e3c9871320ddfd1f33 pcre2-10.43-r0.apk
e2d9d05bf6a3b7642534e174a7fe400269b217983f87784b473e2211c970fdfc git-2.45.4-r0.apk
PAQUETS
