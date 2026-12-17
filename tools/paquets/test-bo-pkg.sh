#!/bin/bash
# bo-pkg (le vrai binaire, musl statique) sur l'hote : installation, mise a
# jour, persistance (on relance le binaire), desinstallation, refus.
# Niveau de preuve : HOST. Le meme binaire tourne dans l'image (voir le banc QEMU).
set -eu
cd "$(dirname "$0")/../.."
BIN=${1:-$(mktemp -d)/bo-pkg}
[ -x "$BIN" ] || tools/release/build_bo_pkg.sh "$BIN" --banc >/dev/null
V=system/pkg-core/tests/vecteurs
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export BO_PKG_RACINE=$T/apps BO_PKG_ETAT=$T/etat/paquets BO_PKG_CLES=$T/cles
printf '# cle de test\n%s\n' "$(cat $V/cle-test.pub)" > "$T/cles"
pkg() { "$BIN" "$@"; }
ok() { echo "ok  $1"; }
non() { echo "ECHEC $1" >&2; exit 1; }

pkg installe $V/demo-1.0.bpkg | grep -q "raison=.*Absent" || non "dependance manquante acceptee"
pkg installe $V/libx-1.5.bpkg | grep -q "BOUCHAUD_PKG_INSTALLE id=libx version=1.5 .*signature=fiable charge=valide" || non "installe libx"
pkg installe $V/demo-1.0.bpkg | grep -q "id=demo version=1.0" || non "installe demo"
[ "$(cat $T/apps/demo/bin/demo)" = ELF-v1 ] && [ -x $T/apps/demo/bin/demo ] || non "contenu / droit d'execution"
ok "installation avec dependance"
# Persistance : un NOUVEAU processus relit l'etat.
pkg liste | grep -q "^demo|1.0|.*|1|$T/apps/demo/bin/demo$" || non "liste apres relance"
pkg liste | grep -q "BOUCHAUD_PKG_LISTE n=2" || non "n=2"
ok "persistance (relance du binaire)"
pkg installe $V/demo-2.0.bpkg | grep -q "version=2.0" || non "mise a jour"
[ "$(cat $T/apps/demo/bin/demo)" = ELF-v2 ] || non "contenu 2.0"
pkg installe $V/demo-1.0.bpkg | grep -q "Retour" || non "anti-retour"
ok "mise a jour et anti-retour"
# Paquet altere : refuse, rien ne change.
python3 - "$V/libx-1.5.bpkg" "$T/altere.bpkg" <<'PY'
import sys; b=bytearray(open(sys.argv[1],'rb').read()); b[-1]^=1; open(sys.argv[2],'wb').write(b)
PY
rm -rf "$T/apps2"; BO_PKG_RACINE=$T/apps2 BO_PKG_ETAT=$T/etat2 pkg installe "$T/altere.bpkg" | grep -q "BOUCHAUD_PKG_REFUS" || non "paquet altere accepte"
[ ! -e "$T/apps2/libx" ] || non "paquet altere ecrit"
BO_PKG_CLES=/nonexistent pkg installe $V/libx-1.5.bpkg | grep -q "AucuneCle" || non "sans cle"
ok "signature, charge, absence de cle"
pkg retire libx | grep -q "Requis" || non "retire libx requis"
pkg retire demo | grep -q "BOUCHAUD_PKG_RETIRE ids=demo" || non "retire demo"
[ ! -e $T/apps/demo ] && [ -e $T/apps/libx ] || non "dossiers apres retrait"
pkg liste | grep -q "n=1" || non "liste apres retrait"
pkg recupere | grep -q "REPRISE ok" || non "reprise"
ok "desinstallation et reprise"

# --- magasin : catalogue signe, fiche, installation par id, mises a jour, espace ---
S=$T/depot; mkdir -p $S; cp $V/demo-1.0.bpkg $V/demo-2.0.bpkg $V/libx-1.5.bpkg $S/
printf 'PNGDATA' > $S/demo.png
python3 tools/paquets/fabrique-index.py --graine-test --sequence 5 -o $S/index.bidx \
  --paquet $S/demo-2.0.bpkg demo-2.0.bpkg "Application de demonstration" $S/demo.png demo.png \
  --paquet $S/libx-1.5.bpkg libx-1.5.bpkg "Bibliotheque partagee"
pkg retire libx >/dev/null
pkg catalogue | grep -q "AUCUN\|REFUS" || non "catalogue sans index"
pkg actualise $S/index.bidx | grep -q "BOUCHAUD_PKG_ACTUALISE sequence=5 n=2 signature=fiable" || non "actualise"
pkg catalogue dem | grep -q "^demo|Demo|2.0|13|non-installe|Application de demonstration$" || non "catalogue / recherche"
pkg fiche demo | grep -q "statut=non-installe .*espace_requis=13 assez_de_place=1 icone=1" || non "fiche"
pkg installe-id demo > $T/prog.txt
grep -q "phase=telechargement pct=100" $T/prog.txt && grep -q "phase=verification" $T/prog.txt && grep -q "id=demo version=2.0" $T/prog.txt || non "installe-id"
grep -q "BOUCHAUD_PKG_INSTALLE id=libx" $T/prog.txt || non "dependance du catalogue installee d'abord"
pkg icone demo | grep -q "BOUCHAUD_PKG_ICONE id=demo octets=7" || non "icone"
[ "$(cat $T/etat/icones/demo.png)" = PNGDATA ] || non "contenu de l'icone"
pkg mises-a-jour | grep -q "BOUCHAUD_PKG_MAJ n=0" || non "maj a jour"
pkg espace | grep -q "BOUCHAUD_PKG_ESPACE quota=50331648 utilise=.* libre=" || non "espace"
# Catalogue plus ancien : refuse ; index altere : refuse ; fichier retenu altere : jamais cru.
python3 tools/paquets/fabrique-index.py --graine-test --sequence 4 -o $S/vieux.bidx --paquet $S/libx-1.5.bpkg libx-1.5.bpkg "x"
pkg actualise $S/vieux.bidx | grep -q "catalogue_recule" || non "retour de sequence accepte"
python3 - "$T/etat/catalogue" <<'PY'
import sys; p=sys.argv[1]; b=bytearray(open(p,'rb').read()); b[20]^=1; open(p,'wb').write(b)
PY
pkg catalogue | grep -q "SignatureNonFiable" || non "catalogue retenu altere cru"
ok "magasin : catalogue signe, fiche, installation par id, icone, espace, sequence"
echo "bo-pkg host : PASS"
