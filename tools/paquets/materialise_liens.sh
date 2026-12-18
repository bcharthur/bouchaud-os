#!/usr/bin/env bash
# Le disque de donnees n'a pas de liens symboliques : chaque lien du stage devient
# une copie de sa cible (liens relatifs, ou absolus lus dans le stage).
#   materialise_liens.sh DOSSIER
set -euo pipefail
OUT=${1:?usage: materialise_liens.sh DOSSIER}
for _ in 1 2 3 4; do
  restant=0
  while IFS= read -r -d '' l; do
    cible=$(readlink "$l")
    case "$cible" in /*) src="$OUT$cible" ;; *) src="$(dirname "$l")/$cible" ;; esac
    if [ -f "$src" ] && [ ! -L "$src" ]; then rm -f "$l"; cp -p "$src" "$l"
    elif [ -L "$src" ]; then restant=1
    elif [ -d "$src" ]; then rm -f "$l"      # lien de dossier : ignore
    else rm -f "$l"; fi
  done < <(find "$OUT" -type l -print0)
  [ "$restant" = 0 ] && break
done
echo "LIENS_MATERIALISES restants=$(find "$OUT" -type l | wc -l)"
