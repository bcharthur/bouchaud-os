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
echo "bo-pkg host : PASS"
