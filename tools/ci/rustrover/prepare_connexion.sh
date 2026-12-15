#!/usr/bin/env bash
# Ajouter les clients du laboratoire au stage issu de prepare_rust.sh.
# Utiliser un stage neuf et la même distribution que le volume de l'IDE.
# SANS_WASM : sortie de tools/paquets/llhttp_sans_wasm.py.
# ALPINE    : racine vérifiée de prepare_atelier_ide.sh (gh, rg, less, jq).
set -euo pipefail
stage=${1:?stage Rust}
clients=${2:?stage-claude du banc runtimes}
ide=${3:?distribution RustRover}
sans_wasm=${4:?sans-wasm.js}
alpine=${5:?racine Alpine}
test -f "$stage/usr/lib/rust/cargo-home/config.toml"
test -f "$ide/plugins/vcs-github/lib/intellij.vcs.github.jar"
test ! -e "$stage/usr/bin/xdg-open"
test ! -e "$stage/usr/bin/claude"
racine=$(cd "$(dirname "$0")/../../.." && pwd)
install -D -m 755 "$clients/usr/lib/node/bin/node" "$stage/usr/lib/node/bin/node"
for f in cli.js package.json LICENSE.md; do
    install -D -m 644 "$clients/usr/lib/claude-code/$f" "$stage/usr/lib/claude-code/$f"
done
install -D -m 644 "$sans_wasm" "$stage/usr/lib/node/sans-wasm.js"
install -D -m 755 "$alpine/bin/bash" "$stage/usr/bin/bash"
install -D -m 755 "$alpine/usr/lib/libreadline.so.8" "$stage/usr/lib/libreadline.so.8"
# Descriptions de terminal : sans elles, less et git refusent d'afficher.
for t in x/xterm x/xterm-256color l/linux s/screen-256color t/tmux-256color d/dumb; do
  install -D -m 644 "$alpine/etc/terminfo/$t" "$stage/etc/terminfo/$t"
done
for b in gh rg less jq; do
    install -D -m 755 "$alpine/usr/bin/$b" "$stage/usr/bin/$b"
done
# RustRover clone avec --recurse-submodules.
for b in git-submodule git-sh-setup git-sh-i18n git-sh-i18n--envsubst; do
    install -D -m 755 "$alpine/usr/libexec/git-core/$b" "$stage/usr/libexec/git-core/$b"
done
mkdir -p "$stage/opt/rustrover/plugins"
cp -r "$ide/plugins/vcs-github" "$stage/opt/rustrover/plugins/"
for b in xdg-open claude; do
    musl-gcc -static-pie -fPIE -O2 -Wall -Werror "$racine/tools/userland/$b.c" -o "$stage/usr/bin/$b"
done
