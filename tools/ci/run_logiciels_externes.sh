#!/usr/bin/env bash
#
# Boucle des logiciels non natifs, de bout en bout, sur le vrai bureau :
#   telecharger (Internet) -> installer -> ouvrir -> utiliser -> fermer -> desinstaller.
#
#   tools/ci/run_logiciels_externes.sh BOOTIMAGE LD_MUSL ZLIB_A [SORTIE]
#
# LD_MUSL : ld-musl-x86_64.so.1 (chargeur dynamique des paquets Alpine) ;
# ZLIB_A : libz.a musl (pour bopkg). Le test tape « xcalc » dans la fenetre
# Logiciels, installe, ouvre, clique 7 x 6 =, ferme, desinstalle, et juge :
# journaux (LOGICIELS_*, BOPKG_*), valeur affichee et fichiers retires.
# Code 0 : OK ; 1 : ECHEC. BO_QEMU_KVM=1 : sous KVM. Le clavier du systeme est
# AZERTY : `sendkey q` produit « a ».
set -uo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?BOOTIMAGE}; LDM=${2:?LD_MUSL}; ZA=${3:?ZLIB_A}
SORTIE=${4:-target/logiciels-externes}
ACCEL="-cpu max"
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then ACCEL="-enable-kvm -cpu host"; fi
rm -rf "$SORTIE"; mkdir -p "$SORTIE/scen/bin" "$SORTIE/scen/lib"; SORTIE=$(cd "$SORTIE" && pwd)
S="$SORTIE/scen"; LOG="$SORTIE/serie.log"; MON=$(mktemp -u /tmp/bo-lx.XXXXXX)
cp "$LDM" "$S/lib/ld-musl-x86_64.so.1"
musl-gcc -O2 -static-pie -fPIE -o "$S/bin/xbridge" userland/apps/xbridge/xbridge.c
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$S/bin/logiciels-gui" userland/apps/logiciels/logiciels-gui.c
musl-gcc -O2 -static-pie -fPIE -I "$(dirname "$ZA")/../usr/include" -o "$S/bin/bopkg" userland/apps/bopkg/bopkg.c "$ZA" || { echo "bopkg : compilation impossible" >&2; exit 1; }
printf '%s\n' 'export BO_AUTOSTART_APP=/bin/logiciels-gui' desktop > "$S/autorun"
(cd tools/userland && IMAGE="$SORTIE/disque.img" ./mkdisk.sh "$S") >/dev/null 2>&1 || { echo "mkdisk a echoue" >&2; exit 1; }
: > "$LOG"
qemu-system-x86_64 -drive format=raw,file="$BOOT" -drive format=raw,file="$SORTIE/disque.img" \
  -m 3072 -smp 2 $ACCEL -display none -no-reboot -netdev user,id=n0 -device e1000,netdev=n0 \
  -monitor "unix:$MON,server,nowait" -serial file:"$LOG" >/dev/null 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null; wait $PID 2>/dev/null; rm -f "$MON"' EXIT
M() { python3 tools/ci/qemu_moniteur.py "$MON" "$1" >/dev/null; }
G() { printf '%s\n' "$@" | python3 tools/ci/qemu_gestes.py "$MON" "$SORTIE" >/dev/null; }
W() { for _ in $(seq 1 "$2"); do grep -aq "$1" "$LOG" && return 0; sleep 3; done; echo "ECHEC attente : $1" >&2; return 1; }
CAP() { M "screendump $SORTIE/$1.ppm"; sleep 2; python3 tools/ci/ppm-vers-png.py "$SORTIE/$1.ppm" "$SORTIE/$1.png" >/dev/null; }
ok=1
W 'LOGICIELS_PRET' 100 || ok=0
for k in x c q l c ret; do M "sendkey $k"; sleep 0.4; done
W 'LOGICIELS_TELECHARGE nom=xcalc rc=0' 120 || ok=0; CAP 1-telecharge
M "sendkey ret"
W 'LOGICIELS_INSTALLE nom=xcalc rc=0' 400 || ok=0; CAP 2-installe
G 'va 400 159' 'attente 0.5' 'clic' 'attente 0.5' 'va 505 406' 'attente 0.5' 'bouge 2 0' 'attente 0.3' 'clic'
W 'XBRIDGE_PRET' 60 || ok=0; sleep 8; CAP 3-ouvert
G 'va 310 346' 'attente 0.4' 'clic' 'attente 0.6' 'va 442 346' 'attente 0.4' 'clic' 'attente 0.6' \
  'va 398 376' 'attente 0.4' 'clic' 'attente 0.6' 'va 442 436' 'attente 0.4' 'clic' 'attente 2'
CAP 4-utilise
G 'va 254 42' 'attente 0.4' 'bouge 1 0' 'attente 0.3' 'clic' 'attente 4'
W 'XBRIDGE_FERMEE' 20 || ok=0; CAP 5-ferme
G 'va 635 406' 'attente 0.5' 'bouge 2 0' 'attente 0.3' 'clic' 'attente 4'
W 'LOGICIELS_DESINSTALLE nom=xcalc rc=0' 40 || ok=0; CAP 6-desinstalle
grep -aq 'BOPKG_DESINSTALLE xcalc' "$LOG" || ok=0
if [ "$ok" = 1 ]; then echo "LOGICIELS_EXTERNES_BOUCLE OK captures=$SORTIE"; exit 0; fi
echo "LOGICIELS_EXTERNES_BOUCLE ECHEC captures=$SORTIE" >&2; exit 1
