#!/usr/bin/env bash
# À partir du résultat du banc noyau.py, jamais depuis le HOME du PC.
set -euo pipefail
umask 077
source_banc="${1:?résultat de noyau.py}/invité"
stage=${2:?répertoire neuf}
mkdir "$stage"
mkdir -p "$stage/usr/"{bin,lib}
cp "$source_banc/usr/bin/ld" "$stage/usr/bin/"
cp "$source_banc/usr/lib/"{libbfd-2.42.so,libctf.so.0,libsframe.so.1,libjansson.so.4,libgcc_s.so} "$stage/usr/lib/"
rust="$stage/usr/lib/rust"
mkdir -p "$rust/cargo-home"
cp -r "$source_banc/usr/lib/rust/bin" "$rust/"
# La distribution musl contient aussi des outils à adresse fixe hors de
# l'espace utilisateur. Garder la bibliothèque et ld PIE du banc.
(
    cd "$source_banc/usr/lib/rust"
    tar --exclude=lib/rustlib/x86_64-unknown-linux-musl/bin \
        -cf - lib
) | tar -xf - -C "$rust"
# RustRover interroge Cargo dans library. Sa configuration remplace
# crates.io par vendor, meme hors ligne et avec un cache Cargo deja rempli.
library="$rust/lib/rustlib/src/rust/library"
if [[ -f "$library/.cargo/config.toml" ]] && grep -q 'directory = "vendor"' "$library/.cargo/config.toml"; then
    test -d "$library/vendor" || { echo "Sources Rust incompletes : library/vendor absent" >&2; exit 1; }
fi
cp -r "$source_banc/cargo/registry" "$source_banc/cargo/config.toml" "$rust/cargo-home/"
cat >>"$rust/cargo-home/config.toml" <<'CONFIG'
[target.x86_64-unknown-linux-musl]
rustflags = ["-C", "linker-flavor=ld", "-C", "linker=/usr/bin/ld", "-C", "link-self-contained=yes"]
CONFIG
