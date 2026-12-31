#!/usr/bin/env bash
# BOUCHAUD_PAQUETS_V1 : installation reelle de bout en bout sous QEMU TCG.
#
#   tools/ci/run_paquets.sh BOOTIMAGE
#
# Deux demarrages sur la MEME zone persistante :
#   1. bo-pkg installe un paquet signe (cle de BANC) et son application tourne
#      depuis /persist/apps ; un paquet altere est refuse ;
#   2. apres redemarrage, l'etat est relu, l'application tourne encore, puis
#      elle est desinstallee.
# Preuve : TCG (noyau reel, /persist reel). Fail-closed : un marqueur manquant
# est rouge. Rien ici ne prouve le lanceur graphique (voir le rapport de PR).
set -euo pipefail
cd "$(dirname "$0")/../.."

BOOT=${1:?usage: run_paquets.sh BOOTIMAGE}
OUT=${OUT:-target/paquets-ci}
SDK=userland/libs/bouchaud-sdk/build-program.sh
rm -rf "$OUT"; mkdir -p "$OUT"

# --- binaires et paquets -----------------------------------------------------
tools/release/build_bo_pkg.sh "$OUT/bo-pkg" --banc >/dev/null
"$SDK" "$OUT/paquet-demo" userland/apps/paquets/demo/paquet-demo.c
FAB=tools/paquets/fabrique-paquet.py
python3 "$FAB" --graine-test --id paquet-demo --nom "Paquet de demonstration" --version 1.0 \
  --lance bin/paquet-demo --fichier "$OUT/paquet-demo:bin/paquet-demo:x" \
  --icone icone.png --fichier src/assets/atelier/apps/notes-104.png:icone.png -o "$OUT/demo.bpkg"
python3 - "$OUT/demo.bpkg" "$OUT/altere.bpkg" <<'PY'
import sys; b=bytearray(open(sys.argv[1],'rb').read()); b[-1]^=1; open(sys.argv[2],'wb').write(b)
PY
python3 "$FAB" --graine-test --publique > "$OUT/paquets.cles"
# Le catalogue signe du depot de banc (les URL sont relatives a la source).
printf 'PNGDATA' > "$OUT/icone.png"
python3 tools/paquets/fabrique-index.py --graine-test --sequence 1 -o "$OUT/depot.bidx" \
  --paquet "$OUT/demo.bpkg" demo.bpkg "Application de demonstration" "$OUT/icone.png" icone.png
# La Bibliotheque (client GUI ring 3) doit se construire comme dans l'image.
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$OUT/bibliotheque-gui" \
  userland/apps/bibliotheque/bibliotheque-gui.c
[ "$(readelf -lW "$OUT/bibliotheque-gui" | grep -c INTERP || true)" = 0 ] || { echo "PAQUETS_FAIL bibliotheque dynamique" >&2; exit 1; }

img() { # img NOM AUTORUN...
  local nom=$1; shift
  local args=()
  for l in "$@"; do args+=(--autorun "$l"); done
  python3 tools/native/make_native_image.py --image "$OUT/$nom.img" \
    --bin bo-pkg="$OUT/bo-pkg" --bin demo.bpkg="$OUT/demo.bpkg" --bin altere.bpkg="$OUT/altere.bpkg" \
    --bin paquets.cles="$OUT/paquets.cles" --bin depot.bidx="$OUT/depot.bidx" --bin icone.png="$OUT/icone.png" "${args[@]}" >/dev/null
}
A1=(
  "echo PAQUETS_BOOT1"
  "/bin/bo-pkg installe /bin/altere.bpkg"
  "/bin/bo-pkg actualise /bin/depot.bidx"
  "/bin/bo-pkg catalogue demo"
  "/bin/bo-pkg fiche paquet-demo"
  "/bin/bo-pkg installe-id paquet-demo"
  "/bin/bo-pkg icone paquet-demo"
  "/bin/bo-pkg liste"
  "/bin/bo-pkg espace"
  "/persist/apps/paquet-demo/bin/paquet-demo"
  "echo PAQUETS_FIN1"
)
A2=(
  "echo PAQUETS_BOOT2"
  "/bin/bo-pkg catalogue"
  "/bin/bo-pkg liste"
  "/persist/apps/paquet-demo/bin/paquet-demo"
  "/bin/bo-pkg retire paquet-demo"
  "/bin/bo-pkg liste"
  "echo PAQUETS_FIN2"
)
img boot1 "${A1[@]}"
img boot2 "${A2[@]}"
# Meme zone persistante : on reporte la zone du demarrage 1 dans l'image 2.
python3 - "$OUT/boot1.img" "$OUT/boot2.img" <<'PY'
import sys, os
a, b = sys.argv[1:3]
ZONE = 262_144 * 512
sa, sb = os.path.getsize(a), os.path.getsize(b)
if sa != sb:
    sys.exit(f"PAQUETS_FAIL raison=archives_de_tailles_differentes {sa} {sb}")
PY

run() { # run IMAGE LOG FIN
  local img=$1 log=$2 fin=$3
  : > "$log"
  qemu-system-x86_64 -drive format=raw,file="$BOOT" -drive format=raw,file="$img" \
    -m 2048 -smp 2 -cpu max -display none -no-reboot -serial file:"$log" &
  local pid=$!
  local deadline=$((SECONDS + ${BO_PAQUETS_DELAI_S:-240}))
  while :; do
    grep -aEq '\*\*\* KERNEL PANIC \*\*\*|DOUBLE FAULT|INVARIANT_VIOLATION' "$log" && { kill -9 $pid; echo "PAQUETS_FAIL raison=fatal" >&2; tail -40 "$log" >&2; exit 1; }
    grep -aFq "$fin" "$log" && break
    kill -0 $pid 2>/dev/null || { sleep 0.3; grep -aFq "$fin" "$log" && break; echo "PAQUETS_FAIL raison=qemu_arrete" >&2; tail -40 "$log" >&2; exit 1; }
    (( SECONDS < deadline )) || { kill -9 $pid; echo "PAQUETS_FAIL raison=echeance" >&2; tail -40 "$log" >&2; exit 1; }
    sleep 0.5
  done
  sleep 1   # laisse l'ecriture persistante se terminer
  kill -TERM $pid 2>/dev/null || true; sleep 0.5; kill -KILL $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
}

run "$OUT/boot1.img" "$OUT/boot1.log" PAQUETS_FIN1
# La zone persistante de l'image 1 (apres le demarrage 1) devient celle de l'image 2.
python3 - "$OUT/boot1.img" "$OUT/boot2.img" <<'PY'
import sys
a, b = sys.argv[1:3]
ZONE = 262_144 * 512
da = open(a, 'rb'); da.seek(-ZONE, 2); z = da.read()
with open(b, 'r+b') as f:
    f.seek(-ZONE, 2); f.write(z)
PY
run "$OUT/boot2.img" "$OUT/boot2.log" PAQUETS_FIN2

clean() { sed 's/\x1b\[[0-9;]*m//g' "$1"; }
ok=1
need() {
  clean "$1" > "$1.propre"
  grep -aEq "$2" "$1.propre" || { echo "PAQUETS_FAIL manque($1): $2" >&2; ok=0; }
}
need "$OUT/boot1.log" 'BOUCHAUD_PKG_REFUS raison=Paquet\(SignatureNonFiable\)|BOUCHAUD_PKG_REFUS raison=Paquet\(ChargeEmpreinte\)'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_ACTUALISE sequence=1 n=1 signature=fiable'
need "$OUT/boot1.log" 'paquet-demo\|Paquet de demonstration\|1.0\|.*\|non-installe\|Application de demonstration'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_FICHE id=paquet-demo .*statut=non-installe .*assez_de_place=1 icone=1'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_PROGRES id=paquet-demo phase=verification'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_INSTALLE id=paquet-demo version=1.0 .*signature=fiable charge=valide'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_ICONE id=paquet-demo octets=7'
# Le PNG du paquet est ouvert par bo-pkg ; le noyau n'en recoit que les pixels.
need "$OUT/boot1.log" 'BOUCHAUD_PKG_ICONE id=paquet-demo statut=prete'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_ESPACE quota=50331648 utilise=[1-9]'
need "$OUT/boot2.log" 'BOUCHAUD_PKG_CATALOGUE sequence=1 n=1'
need "$OUT/boot1.log" 'BOUCHAUD_PKG_LISTE n=1'
need "$OUT/boot1.log" 'PAQUET_DEMO_OK'
need "$OUT/boot2.log" 'paquet-demo\|1.0\|.*\|1\|/persist/apps/paquet-demo/bin/paquet-demo'
need "$OUT/boot2.log" 'BOUCHAUD_PKG_LISTE n=1'
need "$OUT/boot2.log" 'PAQUET_DEMO_OK'
need "$OUT/boot2.log" 'BOUCHAUD_PKG_RETIRE ids=paquet-demo'
need "$OUT/boot2.log" 'BOUCHAUD_PKG_LISTE n=0'
[ "$ok" = 1 ] || { clean "$OUT/boot1.log" | tail -30 >&2; clean "$OUT/boot2.log" | tail -30 >&2; exit 1; }
echo "PAQUETS_QEMU_OK installation, persistance apres redemarrage, execution depuis /persist, desinstallation (TCG)"
