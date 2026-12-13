#!/bin/sh
# Depuis la racine du dépôt, dans Bouchaud OS. Aucun accès au disque de boot.
set -eu
umask 022
export PATH=/usr/lib/rust/bin:/usr/bin:/bin
export CARGO_HOME=${CARGO_HOME:-/usr/lib/rust/cargo-home}
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_TERM_COLOR=never
export CARGO_TARGET_DIR="$PWD/target"

if [ ! -f tools/update/test_ab.rs ] || [ ! -f targets/x86_64-bouchaud_os.json ]; then
    echo "Se placer à la racine de bouchaud-os." >&2
    exit 2
fi
for outil in /usr/lib/rust/bin/rustc /usr/lib/rust/bin/cargo /usr/bin/ld /bin/busybox; do
    if [ ! -x "$outil" ]; then
        echo "Outil absent ou non exécutable dans le volume de développement : $outil" >&2
        exit 2
    fi
done
if [ -d .git ]; then
    git status --short --branch
    git rev-parse HEAD
fi

tests_ab() {
    /bin/busybox mkdir -p target
    rustc --edition 2021 --test tools/update/test_ab.rs -C opt-level=1 \
        -C linker-flavor=ld -C linker=/usr/bin/ld -C link-self-contained=yes \
        -o target/test_ab
    # libtest fragmente la ligne de bilan. La réémettre en une fois
    # empêche les traces disque du noyau de couper la preuve sur COM1.
    statut=0
    bilan=$(./target/test_ab --test-threads=1) || statut=$?
    printf '%s\n' "$bilan"
    return "$statut"
}

noyau() {
    cargo build --offline --locked -j2
    /bin/busybox sha256sum target/x86_64-bouchaud_os/debug/bouchaud-os
}

case "${1:-tout}" in
    tests) tests_ab ;;
    noyau) noyau ;;
    tout) tests_ab; noyau ;;
    *) echo "Usage : /bin/sh tools/ci/rustrover/atelier.sh [tests|noyau|tout]" >&2; exit 2 ;;
esac
