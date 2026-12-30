#!/usr/bin/env bash
# BOUCHAUD_API_NATIVE_V1 -- construit une application native.
#
#   build_application.sh DOSSIER SORTIE.bo      (ex. userland/apps/carnet Carnet.bo)
#   BO_EDITEUR_CLE=cle.pem build_application.sh DOSSIER SORTIE.bo      (signee)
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
# Une mise a jour garde les donnees de la personne si la meme cle la signe.
if [[ -n ${BO_EDITEUR_CLE:-} ]]; then
  python3 "$RACINE/tools/release/signe_application.py" --cle "$BO_EDITEUR_CLE" "$SORTIE" "$SORTIE" >/dev/null
fi
# BOUCHAUD_MAJ_APPLICATIONS_V1 : `maj` du manifeste designe SORTIE.bo ; le systeme
# lit d'abord ce petit fichier, a poser a cote.
if grep -aqE '^maj=https://' "$SORTIE"; then
  grep -aoPm1 '^version=\K.*' "$SORTIE" > "$SORTIE.version"
  [[ -n ${BO_EDITEUR_CLE:-} ]] || { echo "APPLICATION_REFUS maj_sans_cle $NOM : une mise a jour se signe (BO_EDITEUR_CLE)" >&2; exit 1; }
fi
echo "APPLICATION_OK signee=$([[ -n ${BO_EDITEUR_CLE:-} ]] && echo 1 || echo 0) sortie=$SORTIE octets=$(stat -c %s "$SORTIE")"
