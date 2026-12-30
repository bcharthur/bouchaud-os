#!/usr/bin/env bash
# BOUCHAUD_API_NATIVE_V1 -- construit une application native.
#
#   build_application.sh DOSSIER SORTIE.bo      (ex. userland/apps/carnet Carnet.bo)
#
# UN fichier : l'executable, son manifeste et son icone. L'installer, c'est le
# copier dans Applications. Construit hors de l'arbre, comme `build_fichiers.sh`.
set -euo pipefail
SOURCE=$(cd "${1:?usage: build_application.sh DOSSIER SORTIE.bo}" && pwd)
SORTIE=${2:?usage: build_application.sh DOSSIER SORTIE.bo}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
CIBLE=${BO_APPLICATIONS_TARGET_DIR:-$RACINE/target/applications}
NOM=$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$SOURCE/Cargo.toml" | sed -n 1p)
rustup target add --toolchain "$TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null 2>&1 || true
( cd / && CARGO_TARGET_DIR="$CIBLE" cargo +"$TOOLCHAIN" build --release -q --locked \
    --manifest-path "$SOURCE/Cargo.toml" --target x86_64-unknown-linux-musl )
BINAIRE="$CIBLE/x86_64-unknown-linux-musl/release/$NOM"
NOTES=$(readelf -nW "$BINAIRE")
if [[ $NOTES != *0x0000424f* ]]; then
  echo "APPLICATION_REFUS sans_manifeste $NOM : il manque bo::application!" >&2; exit 1
fi
if [[ $(readelf -lW "$BINAIRE") == *INTERP* ]]; then
  echo "APPLICATION_REFUS binaire_dynamique $NOM" >&2; exit 1
fi
mkdir -p "$(dirname "$SORTIE")"
install -m 755 "$BINAIRE" "$SORTIE"
echo "APPLICATION_OK sortie=$SORTIE octets=$(stat -c %s "$SORTIE")"
