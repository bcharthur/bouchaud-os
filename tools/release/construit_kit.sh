#!/usr/bin/env bash
# BOUCHAUD_KIT_V1 -- tout ce qu'il faut pour ecrire une application, sans ce depot.
#
#   construit_kit.sh SORTIE.tar.gz
#
# Le kit ne contient que les fichiers que le compilateur lit vraiment pour une
# application (ses « dep-info »), a la meme place que dans le depot : la
# bibliotheque ne peut pas y differer du systeme. Preuve : tools/ci/test_kit.sh
set -euo pipefail
SORTIE=$(realpath -m "${1:?usage: construit_kit.sh SORTIE.tar.gz}")
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
API=$(sed -n 's/^ *pub const ABI_MINOR: *u[0-9]* *= *\([0-9]*\);.*/\1/p' "$RACINE/src/kernel/native/abi/types.rs" | sed -n 1p)
MAJEURE=$(sed -n 's/^ *pub const ABI_MAJOR: *u[0-9]* *= *\([0-9]*\);.*/\1/p' "$RACINE/src/kernel/native/abi/types.rs" | sed -n 1p)
[[ -n $API && -n $MAJEURE ]] || { echo "KIT_REFUS version de l'API introuvable" >&2; exit 1; }
NOM="bouchaud-kit-$MAJEURE.$API"
KIT="$T/$NOM"

# Ce que le compilateur lit pour Meteo : la bibliotheque entiere, le chiffrement
# et ses autorites compris.
export BO_APPLICATIONS_TARGET_DIR="$T/cible"
"$RACINE/tools/release/build_application.sh" "$RACINE/userland/apps/meteo" "$T/temoin.bo" >/dev/null
cat "$T"/cible/x86_64-unknown-linux-musl/release/deps/*.d | tr ' ' '\n' | sed 's/:$//' | sort -u > "$T/lus"
while IFS= read -r f; do
  [[ -n $f ]] || continue
  f=$(realpath -m "$f")
  [[ $f == "$RACINE"/* && $f != "$RACINE"/userland/apps/* && -f $f ]] || continue
  install -Dm644 "$f" "$KIT/${f#"$RACINE"/}"
done < "$T/lus"
[[ -f $KIT/userland/libs/bo/src/lib.rs && -f $KIT/src/gui/protocole.rs ]] || { echo "KIT_REFUS la bibliotheque manque" >&2; exit 1; }

copie() { install -Dm"$1" "$RACINE/$2" "$KIT/${3:-$2}"; }
for f in userland/libs/bo/Cargo.toml system/tls-core/Cargo.toml rust-toolchain.toml LICENSE LICENSE-MIT LICENSE-APACHE THIRD_PARTY_NOTICES.md; do copie 644 "$f"; done
copie 644 docs/current/ECRIRE_UNE_APPLICATION.md GUIDE.md
for f in nouvelle_application.sh build_application.sh; do copie 755 "tools/release/$f"; done
for f in signe_application.py fabrique_release.py; do copie 644 "tools/release/$f"; done
copie 755 tools/release/kit/bo bo
# Trois applications du systeme, en exemple.
for a in carnet minuteur meteo; do
  while IFS= read -r f; do copie 644 "$f"; done < <(cd "$RACINE" && git ls-files "userland/apps/$a")
done
# Le guide parle du depot ; ici, une seule commande suffit.
sed -i -e 's#tools/release/nouvelle_application.sh "Mes courses" ~/courses#./bo nouvelle "Mes courses" ~/courses#' \
  -e 's#^cargo test --manifest-path ~/courses/Cargo.toml .*#./bo teste ~/courses#' \
  -e 's#tools/release/build_application.sh ~/courses "Mes courses.bo"#./bo construit ~/courses "Mes courses.bo"#' \
  -e 's#`build_application.sh`#`./bo construit`#; s#\[NATIVE_ABI.md\](NATIVE_ABI.md)#`docs/current/NATIVE_ABI.md`, dans le dépôt du système#' \
  -e 's#tools/release/signe_application.py --neuve ~/cles/editeur.pem  *\##./bo cle ~/cles/editeur.pem      \##' \
  -e '/^## Sans ce dépôt/,/^## La première/{/^## La première/!d}' -e '/^Preuve du gabarit/d' \
  -e 's#`tools/release/publie_catalogue.py --cle CLE.pem` les lit#le système les lit#; s# Preuve : `tools/ci/banc_catalogue.py`.*##; s#de ce dépôt, une liste signée#du dépôt du système (github.com/bcharthur/bouchaud-os), une liste signée#' "$KIT/GUIDE.md"
if grep -q 'tools/release\|tools/ci' "$KIT/GUIDE.md"; then echo "KIT_REFUS le guide renvoie au depot" >&2; exit 1; fi
if grep -rlF "$RACINE" "$KIT"; then echo "KIT_REFUS un fichier du kit nomme ce depot" >&2; exit 1; fi

mkdir -p "$(dirname "$SORTIE")"
DATE=$(git -C "$RACINE" log -1 --format=%ct)
tar -C "$T" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$DATE" -c "$NOM" | gzip -9n > "$SORTIE"
echo "KIT_OK api=$MAJEURE.$API fichiers=$(find "$KIT" -type f | wc -l) octets=$(stat -c %s "$SORTIE") sortie=$SORTIE"
