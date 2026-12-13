#!/usr/bin/env bash
# Ajouter les clients du laboratoire au stage issu de prepare_rust.sh.
# Utiliser un stage neuf et la même distribution que le volume de l'IDE.
set -euo pipefail
stage=${1:?stage Rust}
clients=${2:?stage-claude du banc runtimes}
ide=${3:?distribution RustRover}
test -f "$stage/usr/lib/rust/cargo-home/config.toml"
test -f "$ide/plugins/vcs-github/lib/intellij.vcs.github.jar"
test ! -e "$stage/usr/bin/xdg-open"
test ! -e "$stage/usr/bin/claude"
racine=$(cd "$(dirname "$0")/../../.." && pwd)
install -D -m 755 "$clients/usr/lib/node/bin/node" "$stage/usr/lib/node/bin/node"
for f in cli.js package.json LICENSE.md; do
    install -D -m 644 "$clients/usr/lib/claude-code/$f" "$stage/usr/lib/claude-code/$f"
done
mkdir -p "$stage/opt/rustrover/plugins"
cp -r "$ide/plugins/vcs-github" "$stage/opt/rustrover/plugins/"
for b in xdg-open claude; do
    musl-gcc -static-pie -fPIE -O2 -Wall -Werror "$racine/tools/userland/$b.c" -o "$stage/usr/bin/$b"
done
