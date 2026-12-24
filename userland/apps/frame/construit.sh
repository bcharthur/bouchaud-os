#!/usr/bin/env bash
# construit.sh DOSSIER -> ce que l'image pose dans /usr/lib/frame
# frame-rust est pris a un commit fixe, adapte par portage/applique.py et compile
# dans un conteneur Debian 13, la glibc des programmes Linux de Bouchaud OS.
set -euo pipefail
ici=$(cd "$(dirname "$0")" && pwd); sortie=$(mkdir -p "$1" && cd "$1" && pwd)
commit=5e1c0e58e0198440ebd05b648854497994b05570
cache=${FRAME_CACHE:-$HOME/.cache/bouchaud-frame}; amont=$cache/$commit; src=$cache/arbre
if [ ! -d "$amont/.git" ]; then
  mkdir -p "$amont"; git -C "$amont" init -q
  git -C "$amont" fetch -q --depth 1 https://github.com/aliumutidiz/frame-rust "$commit"
  git -C "$amont" checkout -q -f "$commit"
fi
[ "$(git -C "$amont" rev-parse HEAD)" = "$commit" ]
neuf=$(mktemp -d); trap 'rm -rf -- "$neuf"' EXIT
git -C "$amont" archive "$commit" | tar x -C "$neuf"
python3 "$ici/portage/applique.py" "$neuf"
cp "$ici/portage/Cargo.lock" "$neuf/Cargo.lock"
# L'arbre compile garde ses dates : seul ce qui change est recompile.
mkdir -p "$src"; rsync -rc --delete --exclude /target "$neuf/" "$src/"
docker run --rm -v "$src":/w -v "$cache/cargo":/usr/local/cargo/registry -w /w rust:1-trixie bash -c \
  'apt-get update -qq && apt-get install -y -qq pkg-config libasound2-dev >/dev/null 2>&1
   cargo build --locked --release -p frame-ui -p frame-fond; r=$?; chown -R '"$(id -u):$(id -g)"' target; exit $r'
cp "$src"/target/release/{frame-ui,frame-fond,frame-tools} "$ici/reglages.json" "$sortie/"
rm -rf "$sortie/fonds"; mkdir "$sortie/fonds"; cp -r "$ici/fonds/carene" "$sortie/fonds/"
[ -f "$sortie/libmpv.so.2" ] && [ -n "${FRAME_GARDE_MPV:-}" ] || "$ici/mpv.sh" "$sortie"
cp "$src/LICENSE" "$sortie/LICENSE"
# Les licences des paquets lies demandent que leur texte suive le binaire.
rm -rf "$sortie/licences"; mkdir -p "$sortie/licences"
docker run --rm -v "$src":/w:ro -v "$cache/cargo":/usr/local/cargo/registry:ro -w /w rust:1-trixie \
  cargo tree --offline --locked -p frame-ui -p frame-fond -e normal,build --prefix none -f '{p}|{l}' 2>/dev/null \
  | sed 's/ (\*)$//; s/ (proc-macro)//; s/ (\/w[^)]*)//' | sort -u | sed '/^$/d' > "$sortie/licences/paquets.txt"
while IFS=' |' read -r nom version _; do
  for d in "$cache"/cargo/src/*/"$nom-${version#v}"; do
    for t in "$d"/LICEN[SC]E* "$d"/COPYING* "$d"/NOTICE*; do
      [ ! -f "$t" ] || cp "$t" "$sortie/licences/$nom-${version#v}-$(basename "$t")"
    done
  done
done < "$sortie/licences/paquets.txt"
[ "$(wc -l < "$sortie/licences/paquets.txt")" -gt 100 ] || { echo "licences des paquets absentes" >&2; exit 1; }
