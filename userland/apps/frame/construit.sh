#!/usr/bin/env bash
# frame-fond : construit.sh DOSSIER -> DOSSIER/frame-fond et DOSSIER/scene
# frame-rust est pris a un commit fixe et compile dans un conteneur Debian 13,
# la glibc des programmes Linux de Bouchaud OS.
set -euo pipefail
ici=$(cd "$(dirname "$0")" && pwd); sortie=$(mkdir -p "$1" && cd "$1" && pwd)
commit=c355a288a0a4ba49d305f22ecbf44eba6a11d0de
cache=${FRAME_CACHE:-$HOME/.cache/bouchaud-frame}; src=$cache/$commit
if [ ! -d "$src/.git" ]; then
  mkdir -p "$src"; git -C "$src" init -q
  git -C "$src" fetch -q --depth 1 https://github.com/aliumutidiz/frame-rust "$commit"
fi
git -C "$src" checkout -q -f "$commit"
rm -rf "$src/crates/fond"; mkdir -p "$src/crates/fond"
cp -r "$ici/Cargo.toml" "$ici/src" "$src/crates/fond/"
cd "$src"
remplace() { grep -qF -- "$2" "$1" || { echo "frame-rust a change : $1" >&2; exit 1; }; sed -i "s|$2|$3|" "$1"; }
remplace Cargo.toml '    "crates/tools",' '    "crates/tools", "crates/fond",'
remplace crates/render/Cargo.toml '"dx12", "vulkan", "wgsl"' '"dx12", "vulkan", "gles", "wgsl"'
remplace crates/render/Cargo.toml 'pangocairo = "0.22"' ''
remplace crates/render/src/context.rs 'Vulkan => wgpu::Backends::VULKAN' 'Vulkan => wgpu::Backends::GL'
cp "$ici/sans_pango.rs" crates/render/src/linux/music_text.rs
docker run --rm -v "$src":/w -v "$cache/cargo":/usr/local/cargo/registry -w /w rust:1-trixie bash -c \
  'apt-get update -qq && apt-get install -y -qq pkg-config libasound2-dev >/dev/null 2>&1
   cargo build --release -p frame-fond && chown -R '"$(id -u):$(id -g)"' target Cargo.lock'
cp target/release/frame-fond "$sortie/"; rm -rf "$sortie/scene"; cp -r "$ici/scene" "$sortie/scene"
cp LICENSE "$sortie/LICENSE"
# Les licences des paquets lies demandent que leur texte suive le binaire.
rm -rf "$sortie/licences"; mkdir -p "$sortie/licences"
docker run --rm -v "$src":/w:ro -v "$cache/cargo":/usr/local/cargo/registry:ro -w /w rust:1-trixie \
  cargo tree --offline --locked -p frame-fond -e normal,build --prefix none -f '{p}|{l}' 2>/dev/null \
  | sed 's/ (\*)$//; s/ (proc-macro)//; s/ (\/w[^)]*)//' | sort -u > "$sortie/licences/paquets.txt"
while IFS=' |' read -r nom version _; do
  for d in "$cache"/cargo/src/*/"$nom-${version#v}"; do
    for t in "$d"/LICEN[SC]E* "$d"/COPYING* "$d"/NOTICE*; do
      [ ! -f "$t" ] || cp "$t" "$sortie/licences/$nom-${version#v}-$(basename "$t")"
    done
  done
done < "$sortie/licences/paquets.txt"
[ "$(wc -l < "$sortie/licences/paquets.txt")" -gt 100 ] || { echo "licences des paquets absentes" >&2; exit 1; }
