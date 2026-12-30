#!/usr/bin/env bash
# Le gabarit de `nouvelle_application.sh` se cree, se teste et se construit.
# Sortie : NOUVELLE_APPLICATION_OK
set -euo pipefail
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
OUTIL="$RACINE/tools/release/nouvelle_application.sh"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
CHAINE=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$RACINE/rust-toolchain.toml")
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$T/cible} BO_APPLICATIONS_TARGET_DIR=${CARGO_TARGET_DIR:-$T/cible}

DIT=$("$OUTIL" "Mes Études & moi" "$T/app")
[[ $DIT == *"id=mes-etudes-moi "* ]] || { echo "NOUVELLE_APPLICATION_ECHEC identifiant : $DIT" >&2; exit 1; }
( cd / && cargo +"$CHAINE" test -q --locked --manifest-path "$T/app/Cargo.toml" --target x86_64-unknown-linux-gnu )
"$RACINE/tools/release/build_application.sh" "$T/app" "$T/Mes Études & moi.bo"
grep -aq "nom=Mes Études & moi" "$T/Mes Études & moi.bo"

# Ce qui casserait le code produit, ou un travail deja la, est refuse.
for nom in 'a"b' 'a/b' '.cache' '12' 'a\b' 'a{b' "$(printf 'x%.0s' {1..41})"; do
  if "$OUTIL" "$nom" "$T/refuse" 2>/dev/null; then echo "NOUVELLE_APPLICATION_ECHEC accepte « $nom »" >&2; exit 1; fi
done
[ ! -e "$T/refuse" ]
if "$OUTIL" "Autre" "$T/app" 2>/dev/null; then echo "NOUVELLE_APPLICATION_ECHEC ecrase un dossier" >&2; exit 1; fi
echo NOUVELLE_APPLICATION_OK
