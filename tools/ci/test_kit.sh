#!/usr/bin/env bash
# BOUCHAUD_KIT_V1 : le kit suffit, seul. Il est deplie hors du depot, une application
# y nait, se teste, se construit et se signe ; aucun fichier du depot n'est lu.
# Sortie : KIT_AUTONOME_OK
set -euo pipefail
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
echec() { echo "KIT_AUTONOME_ECHEC $1" >&2; exit 1; }
"$RACINE/tools/release/construit_kit.sh" "$T/kit.tar.gz"
"$RACINE/tools/release/construit_kit.sh" "$T/encore.tar.gz" >/dev/null
cmp -s "$T/kit.tar.gz" "$T/encore.tar.gz" || echec "deux constructions different"
mkdir "$T/ailleurs"; tar -C "$T/ailleurs" -xzf "$T/kit.tar.gz"
KIT=$(echo "$T"/ailleurs/bouchaud-kit-*)
export BO_APPLICATIONS_TARGET_DIR="$T/cible"
cd "$T/ailleurs"
"$KIT/bo" pret
"$KIT/bo" nouvelle "Mes Études" "$T/app" >/dev/null
"$KIT/bo" teste "$T/app"
"$KIT/bo" cle "$T/editeur.pem" >/dev/null
if "$KIT/bo" cle "$T/editeur.pem" >/dev/null 2>&1; then echec "une cle ecrasee"; fi
[[ $(stat -c %a "$T/editeur.pem") = 600 ]] || echec "la cle est lisible par d'autres"
[[ $(BO_EDITEUR_CLE="$T/editeur.pem" "$KIT/bo" construit "$T/app") == *"signee=1"* ]] || echec "l'application n'est pas signee"
sed -i 's/^bo::application! {.*/bo::application! { nom: "Mes Études", version: "1.0", documents: oui, reseau: ["exemple.org:443"] }/' "$T/app/src/main.rs"
"$KIT/bo" construit "$T/app" >/dev/null
DIT=$("$KIT/bo" dit "Mes Études.bo")
[[ $DIT == $'api=1.11\nnom=Mes Études\nversion=1.0\nacces=documents\nreseau=exemple.org:443' ]] || echec "elle n'annonce pas tout : $DIT"
if "$KIT/bo" dit "$KIT/GUIDE.md" >/dev/null 2>&1; then echec "n'importe quel fichier passe pour une application"; fi
for a in carnet minuteur meteo; do "$KIT/bo" construit "$KIT/userland/apps/$a" "$T/$a.bo" >/dev/null; done
if grep -hF "$RACINE/" "$T"/cible/*/release/deps/*.d "$T"/cible/tests/*/debug/deps/*.d; then echec "le kit lit encore le depot"; fi
echo KIT_AUTONOME_OK
